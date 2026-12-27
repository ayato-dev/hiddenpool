//! The dialog with the list of groups or of stages: one place to add, rename, recolour, move
//! and delete (07 §3.5, §3.17). Every change applies at once.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, Task, Window, div, px,
};
use hp_domain::command::profiles::{
    GroupCreate, GroupDelete, GroupUpdate, StageCreate, StageDelete, StageUpdate,
};
use hp_domain::error::CommandError;
use hp_domain::profile::{GroupName, LabelColor, ProfileCard, StageName};
use hp_domain::text::TextProblem;
use hp_domain::{GroupId, StageId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::dot;
use hp_ui::components::form::{Problem, TextField};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::MenuButton;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::store::{Cards, Changed, Label, Lists, ProfilesStore};
use super::{entries, explain_text, label_color, send, undo};
use crate::ui::confirm::{self, Question};
use crate::ui::written::{SavesFields, Written};
use crate::ui::{Ui, exchange, i18n, window};

/// The answer to a change that is on its way.
type Sent = Task<Result<(), CommandError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Groups,
    Stages,
}

/// A row of either list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Id {
    Group(GroupId),
    Stage(StageId),
}

/// What to change in a row; the rest stays.
#[derive(Default)]
struct Edit<'a> {
    name: Option<&'a str>,
    color: Option<LabelColor>,
    order: Option<usize>,
}

/// The same, ready to be sent.
pub enum Change {
    Group(GroupUpdate),
    Stage(StageUpdate),
}

impl Edit<'_> {
    fn of(self, id: Id) -> Result<Change, TextProblem> {
        let Self { name, color, order } = self;
        Ok(match id {
            Id::Group(group_id) => Change::Group(GroupUpdate {
                group_id,
                name: name.map(GroupName::new).transpose()?,
                color,
                order,
            }),
            Id::Stage(stage_id) => Change::Stage(StageUpdate {
                stage_id,
                name: name.map(StageName::new).transpose()?,
                color,
                order,
            }),
        })
    }
}

struct Row {
    id: Id,
    color: LabelColor,
    name: Entity<InputState>,
    /// How many profiles it has.
    used: usize,
    _subscription: Subscription,
}

struct Labels {
    list: List,
    store: Entity<ProfilesStore>,
    rows: Vec<Row>,
    /// The names of the rows.
    written: Written<Id>,
    /// The name of the next one, and what is wrong with it.
    new: Entity<InputState>,
    problem: Option<SharedString>,
    /// The core is adding it; a second press must not add another.
    is_adding: bool,
    _subscriptions: Vec<Subscription>,
}

pub fn open(list: List, window: &mut Window, cx: &mut App) {
    let labels = cx.new(|cx| Labels::new(list, window, cx));
    let first_field = labels.read(cx).new.clone();
    let title = match list {
        List::Groups => "groups.title",
        List::Stages => "stages.title",
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog::titled(dialog, i18n::text(title, cx), metrics::WINDOW, cx).child(labels.clone())
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    first_field.update(cx, |field, cx| field.focus(window, cx));
}

/// How many of the profiles are known to have the label.
fn having(id: Id, profiles: &Cards) -> usize {
    match id {
        Id::Group(id) => profiles.count_in(Some(id)),
        Id::Stage(id) => {
            let at_it = profiles.iter().filter(|card| card.stage_id == Some(id));
            at_it.count()
        }
    }
}

/// The rows of the list, each with how many profiles it has.
fn read(list: List, lists: &Lists) -> Vec<(Label<Id>, usize)> {
    fn rows<I>(labels: Vec<Label<I>>, id: fn(I) -> Id, lists: &Lists) -> Vec<(Label<Id>, usize)> {
        let labels = labels.into_iter().map(|label| {
            let (id, name, color) = (id(label.id), label.name, label.color);
            (Label { id, name, color }, having(id, &lists.profiles))
        });
        labels.collect()
    }
    match list {
        List::Groups => rows(lists.group_labels(), Id::Group, lists),
        List::Stages => rows(lists.stage_labels(), Id::Stage, lists),
    }
}

/// Sends a new one.
fn send_new(list: List, name: &str, color: LabelColor, cx: &App) -> Result<Sent, TextProblem> {
    let core = &Ui::global(cx).core;
    Ok(match list {
        List::Groups => {
            let name = GroupName::new(name)?;
            let answer = core.call(GroupCreate { name, color });
            cx.spawn(async move |_| answer.await.map(|_| ()))
        }
        List::Stages => {
            let name = StageName::new(name)?;
            let answer = core.call(StageCreate { name, color });
            cx.spawn(async move |_| answer.await.map(|_| ()))
        }
    })
}

impl SavesFields for Labels {
    type Field = Id;
    type Change = Change;

    fn written(&mut self) -> &mut Written<Id> {
        &mut self.written
    }

    /// The name of a deleted one is forgotten at once.
    fn is_there(&self, _: &App) -> bool {
        true
    }

    fn change_of(&self, id: Id, cx: &App) -> Result<Change, SharedString> {
        let name = self.written.value(id, cx);
        let edit = Edit {
            name: Some(&name),
            ..Edit::default()
        };
        edit.of(id).map_err(|problem| refused(problem, cx))
    }

    fn change(&self, change: Change, cx: &mut App) -> Sent {
        self.store.clone().update(cx, |store, cx| match change {
            Change::Group(request) => store.change_group(request, cx),
            Change::Stage(request) => store.change_stage(request, cx),
        })
    }
}

fn refused(problem: TextProblem, cx: &App) -> SharedString {
    explain_text(problem, "form.name_empty", cx)
}

impl Labels {
    fn new(list: List, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let hint = match list {
            List::Groups => "groups.new",
            List::Stages => "stages.new",
        };
        let new = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(hint, cx)));
        let mut subscriptions = vec![
            cx.subscribe_in(&store, window, |this, _, _: &Changed, window, cx| {
                this.fill(window, cx);
            }),
            cx.subscribe_in(&new, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add(window, cx),
                InputEvent::Change => {
                    if this.problem.take().is_some() {
                        cx.notify();
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            }),
        ];
        subscriptions.extend(Self::save_at_the_end(cx));
        let mut labels = Self {
            list,
            store,
            rows: Vec::new(),
            written: Written::new([]),
            new,
            problem: None,
            is_adding: false,
            _subscriptions: subscriptions,
        };
        labels.fill(window, cx);
        labels
    }

    /// Follows the core and keeps the fields of the rows that are still there.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.rows);
        for (label, used) in read(self.list, self.store.read(cx).lists()) {
            let Label { id, name, color } = label;
            let kept = old.iter().position(|row| row.id == id);
            let kept = kept.map(|ix| old.swap_remove(ix));
            let row = kept.unwrap_or_else(|| self.row(id, window, cx));
            self.written.follow(id, name, window, cx);
            self.rows.push(Row { color, used, ..row });
        }
        for gone in old {
            self.written.forget(gone.id);
        }
        cx.notify();
    }

    fn row(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let name = cx.new(|cx| InputState::new(window, cx));
        self.written.add(id, name.clone().into());
        let subscription = cx.subscribe_in(&name, window, move |this, _, event, window, cx| {
            let is_left = matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. });
            if is_left && this.written.value(id, cx).trim().is_empty() {
                // An emptied name is a change of mind, not a wish for no name.
                this.written.give_up(id, window, cx);
            }
            this.on_input(id, event, window, cx);
        });
        Row {
            id,
            color: LabelColor::default(),
            name,
            used: 0,
            _subscription: subscription,
        }
    }

    /// Only a name can be wrong, and the names are saved as fields.
    fn edit(&self, id: Id, edit: Edit<'_>, cx: &mut App) {
        if let Ok(change) = edit.of(id) {
            exchange::tell(self.change(change, cx), cx);
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_adding {
            return;
        }
        let name = self.new.read(cx).value();
        if name.trim().is_empty() {
            self.new.update(cx, |field, cx| field.focus(window, cx));
            return;
        }
        // The next colour that nobody has, so that a new label is told apart at once.
        let color = LabelColor::ALL
            .into_iter()
            .find(|color| self.rows.iter().all(|row| row.color != *color))
            .unwrap_or_default();
        let sent = match send_new(self.list, &name, color, cx) {
            Ok(sent) => sent,
            Err(problem) => {
                self.problem = Some(refused(problem, cx));
                cx.notify();
                return;
            }
        };
        self.is_adding = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = sent.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_adding = false;
                if answer.is_ok() {
                    undo::forget(cx);
                }
                match answer {
                    // The next name may have been begun meanwhile.
                    Ok(()) if this.new.read(cx).value() == name => {
                        this.new
                            .update(cx, |field, cx| field.set_value("", window, cx));
                    }
                    Ok(()) => {}
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn row_element(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let row = &self.rows[ix];
        let id = row.id;
        let this = cx.entity();
        // Out of the id: after a change of the list no button stands for another row.
        let key = |part: &str| -> SharedString {
            match id {
                Id::Group(id) => format!("group-{id}-{part}").into(),
                Id::Stage(id) => format!("stage-{id}-{part}").into(),
            }
        };
        let recolor = this.clone();
        let colors = entries::colors(row.color, move |color, _, cx| {
            let edit = Edit {
                color: Some(color),
                ..Edit::default()
            };
            recolor.update(cx, |this, cx| this.edit(id, edit, cx));
        });
        let mover = |part: &str, icon: Icon, name: &str, to: Option<usize>| {
            let this = this.clone();
            IconButton::new(key(part), icon, i18n::text(name, cx), move |_, cx| {
                let edit = Edit {
                    order: to,
                    ..Edit::default()
                };
                this.update(cx, |this, cx| this.edit(id, edit, cx));
            })
            .enabled(to.is_some())
        };
        let below = (ix + 1 < self.rows.len()).then_some(ix + 1);
        let (used, name) = (row.used, self.written.kept(id));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(metrics::LINE_SPACE)
            .child(
                MenuButton::new(
                    key("color"),
                    i18n::text("form.color", cx),
                    dot(label_color(row.color, cx)),
                    colors,
                )
                .size(px(64.), metrics::CONTROL),
            )
            .child(TextField::new(&row.name, i18n::text("form.name", cx)))
            .child(
                div()
                    .flex_none()
                    .w(px(36.))
                    .text_center()
                    .text_role(TextRole::Small)
                    .text_color(t.text.tertiary)
                    .child(i18n::number(used, cx)),
            )
            .child(mover("up", Icon::Up, "form.up", ix.checked_sub(1)))
            .child(mover("down", Icon::Down, "form.down", below))
            .child(IconButton::new(
                key("delete"),
                Icon::Bin,
                i18n::text("form.delete", cx),
                move |window, cx| delete(id, &name, window, cx),
            ))
    }
}

/// Asks only when profiles may lose the label, wherever they are.
fn delete(id: Id, name: &str, window: &mut Window, cx: &mut App) {
    let run = move |_: &mut Window, cx: &mut App| match id {
        Id::Group(group_id) => send(GroupDelete { group_id }, cx, |_, _, cx| undo::forget(cx)),
        Id::Stage(stage_id) => send(
            StageDelete {
                stage_id,
                move_to_stage_id: None,
            },
            cx,
            |_, _, cx| undo::forget(cx),
        ),
    };
    let (title, text, yes) = match id {
        Id::Group(_) => (
            "groups.delete_title",
            "groups.delete_text",
            "groups.delete_yes",
        ),
        Id::Stage(_) => (
            "stages.delete_title",
            "stages.delete_text",
            "stages.delete_yes",
        ),
    };
    let lists = entries::lists(cx);
    let in_bin = having(id, &lists.bin);
    let used = having(id, &lists.profiles) + in_bin;
    // The group of a locked profile is known, and its stage is not.
    let mut everywhere = lists.profiles.iter().chain(lists.bin.iter());
    let may_be_hidden = matches!(id, Id::Stage(_)) && everywhere.any(ProfileCard::is_locked);
    let told = [
        (used > 0).then(|| i18n::text_counted(text, used, cx)),
        (in_bin > 0).then(|| {
            let in_bin = i18n::number(in_bin, cx);
            i18n::text_with("form.used_in_bin", "count", &in_bin, cx)
        }),
        may_be_hidden.then(|| i18n::text("stages.delete_locked", cx)),
    ];
    let told: Vec<SharedString> = told.into_iter().flatten().collect();
    if told.is_empty() {
        return run(window, cx);
    }
    let question = Question {
        title: i18n::text_with(title, "name", name, cx),
        text: told.join(" ").into(),
        yes: i18n::text(yes, cx),
    };
    confirm::ask(question, run, window, cx);
}

impl Render for Labels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let rows: Vec<_> = (0..self.rows.len())
            .map(|ix| self.row_element(ix, cx).into_any_element())
            .collect();
        let problem = self.written.any_problem().or_else(|| self.problem.clone());
        let add = i18n::text("form.add", cx);
        let add = Action::new("add-label", add, ActionLook::Main, move |window, cx| {
            this.update(cx, |this, cx| this.add(window, cx));
        });
        let new = div()
            .flex()
            .gap(metrics::GAP)
            .child(TextField::new(&self.new, i18n::text("form.name", cx)))
            .child(add.icon(Icon::Plus).busy(self.is_adding));
        Contents::new()
            .child(dialog::lines().children(rows))
            .children(problem.map(Problem::new))
            .child(new)
    }
}
