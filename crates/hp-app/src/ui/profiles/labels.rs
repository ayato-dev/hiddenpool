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
use hp_domain::profile::{GroupName, LabelColor, StageName};
use hp_domain::text::TextProblem;
use hp_domain::{GroupId, StageId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::dot;
use hp_ui::components::form::{Problem, TextField};
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::menu::MenuButton;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::store::{Changed, Label, Lists, ProfilesStore};
use super::{entries, explain_text, label_color, send};
use crate::ui::confirm::{self, Question};
use crate::ui::written::Written;
use crate::ui::{Ui, exchange, i18n, window};

/// The answer to a change that is on its way.
type Sent<T> = Task<Result<T, CommandError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Groups,
    Stages,
}

/// A row of either list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Id {
    Group(GroupId),
    Stage(StageId),
}

/// Where a name is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    /// That of the next one.
    New,
    Of(Id),
}

/// What to change in a row; the rest stays.
#[derive(Default)]
struct Edit<'a> {
    name: Option<&'a str>,
    color: Option<LabelColor>,
    order: Option<usize>,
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
    written: Written<Field>,
    /// The name of the next one.
    new: Entity<InputState>,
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

/// The rows of the list, each with how many profiles it has.
fn read(list: List, lists: &Lists) -> Vec<(Label<Id>, usize)> {
    fn with<I: Copy>(
        labels: Vec<Label<I>>,
        id: fn(I) -> Id,
        used: impl Fn(I) -> usize,
    ) -> Vec<(Label<Id>, usize)> {
        let labels = labels.into_iter().map(|label| {
            let used = used(label.id);
            let Label { name, color, .. } = label;
            let id = id(label.id);
            (Label { id, name, color }, used)
        });
        labels.collect()
    }
    let profiles = &lists.profiles;
    match list {
        List::Groups => with(lists.group_labels(), Id::Group, |id| {
            profiles.count_in(Some(id))
        }),
        List::Stages => with(lists.stage_labels(), Id::Stage, |id| {
            let at_it = profiles.iter().filter(|card| card.stage_id == Some(id));
            at_it.count()
        }),
    }
}

/// Sends a change of a row. Ends with the name the core has for it now.
fn send_edit(id: Id, edit: &Edit<'_>, cx: &App) -> Result<Sent<SharedString>, TextProblem> {
    let Edit { name, color, order } = *edit;
    let core = &Ui::global(cx).core;
    Ok(match id {
        Id::Group(group_id) => {
            let answer = core.call(GroupUpdate {
                group_id,
                name: name.map(GroupName::new).transpose()?,
                color,
                order,
            });
            cx.spawn(async move |_| Ok(answer.await?.name.to_string().into()))
        }
        Id::Stage(stage_id) => {
            let answer = core.call(StageUpdate {
                stage_id,
                name: name.map(StageName::new).transpose()?,
                color,
                order,
            });
            cx.spawn(async move |_| Ok(answer.await?.name.to_string().into()))
        }
    })
}

/// Sends a new one.
fn send_new(list: List, name: &str, color: LabelColor, cx: &App) -> Result<Sent<()>, TextProblem> {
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

impl Labels {
    fn new(list: List, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = Ui::global(cx).profiles.clone();
        let hint = match list {
            List::Groups => "groups.new",
            List::Stages => "stages.new",
        };
        let new = cx.new(|cx| InputState::new(window, cx).placeholder(i18n::text(hint, cx)));
        let subscriptions = vec![
            cx.subscribe_in(&store, window, |this, _, _: &Changed, window, cx| {
                this.fill(window, cx);
            }),
            cx.on_release(Self::save_the_rest),
            cx.subscribe_in(&new, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add(window, cx),
                InputEvent::Change => this.forgive(Field::New, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }),
        ];
        let mut labels = Self {
            list,
            store,
            rows: Vec::new(),
            written: Written::new([]),
            new,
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
            self.written.follow(Field::Of(id), name, window, cx);
            self.rows.push(Row { color, used, ..row });
        }
        for gone in old {
            self.written.forget(Field::Of(gone.id));
        }
        cx.notify();
    }

    fn row(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let name = cx.new(|cx| InputState::new(window, cx));
        self.written.add(Field::Of(id), name.clone().into());
        let subscription =
            cx.subscribe_in(
                &name,
                window,
                move |this, _, event, window, cx| match event {
                    InputEvent::Blur | InputEvent::PressEnter { .. } => this.rename(id, window, cx),
                    InputEvent::Change => this.forgive(Field::Of(id), cx),
                    InputEvent::Focus => {}
                },
            );
        Row {
            id,
            color: LabelColor::default(),
            name,
            used: 0,
            _subscription: subscription,
        }
    }

    fn rename(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let field = Field::Of(id);
        if !self.written.is_new(field, cx) {
            return;
        }
        let name = self.written.value(field, cx);
        if name.trim().is_empty() {
            // An emptied name is a change of mind, not a wish for no name.
            self.written.give_up(field, window, cx);
            return;
        }
        let edit = Edit {
            name: Some(&name),
            ..Edit::default()
        };
        self.edit(id, &edit, window, cx);
    }

    /// The dialog goes away together with the field the person was typing in, and not always tells
    /// the field that it has been left.
    fn save_the_rest(&mut self, cx: &mut App) {
        for field in self.written.new_ones(cx) {
            let name = self.written.value(field, cx);
            let edit = Edit {
                name: Some(&name),
                ..Edit::default()
            };
            if let Field::Of(id) = field
                && self.written.problem(field).is_none()
                && let Ok(sent) = send_edit(id, &edit, cx)
            {
                exchange::tell(sent, cx);
            }
        }
    }

    fn edit(&mut self, id: Id, edit: &Edit<'_>, window: &mut Window, cx: &mut Context<Self>) {
        let field = Field::Of(id);
        let sent = match send_edit(id, edit, cx) {
            Ok(sent) => sent,
            Err(problem) => return self.refuse(field, problem, cx),
        };
        let written = edit.name.map(str::to_owned);
        cx.spawn_in(window, async move |this, cx| {
            let answer = sent.await;
            // The dialog may be closed by now.
            let _ = this.update_in(cx, |this, window, cx| {
                match (answer, written) {
                    (Ok(name), Some(written)) => {
                        this.written.follow(field, name, window, cx);
                        this.written.settle(field, &written, window, cx);
                    }
                    (Ok(_), None) => {}
                    (Err(error), _) => {
                        let problem = window::explain(&error, cx);
                        this.written.refuse(field, problem);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refuse(&mut self, field: Field, problem: TextProblem, cx: &mut Context<Self>) {
        let problem = explain_text(problem, "form.name_empty", cx);
        self.written.refuse(field, problem);
        cx.notify();
    }

    /// What is being corrected needs no blame.
    fn forgive(&mut self, field: Field, cx: &mut Context<Self>) {
        if self.written.forgive(field) {
            cx.notify();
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
            Err(problem) => return self.refuse(Field::New, problem, cx),
        };
        self.is_adding = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = sent.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_adding = false;
                match answer {
                    // The next name may have been begun meanwhile.
                    Ok(()) if this.new.read(cx).value() == name => {
                        this.new
                            .update(cx, |field, cx| field.set_value("", window, cx));
                    }
                    Ok(()) => {}
                    Err(error) => {
                        let problem = window::explain(&error, cx);
                        this.written.refuse(Field::New, problem);
                    }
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
        let colors = entries::colors(row.color, move |color, window, cx| {
            let edit = Edit {
                color: Some(color),
                ..Edit::default()
            };
            recolor.update(cx, |this, cx| this.edit(id, &edit, window, cx));
        });
        let mover = |part: &str, icon: Icon, name: &str, to: Option<usize>| {
            let this = this.clone();
            IconButton::new(key(part), icon, i18n::text(name, cx), move |window, cx| {
                let edit = Edit {
                    order: to,
                    ..Edit::default()
                };
                this.update(cx, |this, cx| this.edit(id, &edit, window, cx));
            })
            .enabled(to.is_some())
        };
        let below = (ix + 1 < self.rows.len()).then_some(ix + 1);
        let (used, name) = (row.used, self.written.kept(Field::Of(id)));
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
                move |window, cx| delete(id, &name, used, window, cx),
            ))
    }
}

/// Asks only when profiles would lose the label.
fn delete(id: Id, name: &str, used: usize, window: &mut Window, cx: &mut App) {
    let run = move |_: &mut Window, cx: &mut App| match id {
        Id::Group(group_id) => send(GroupDelete { group_id }, cx, |_, _, _| {}),
        Id::Stage(stage_id) => send(
            StageDelete {
                stage_id,
                move_to_stage_id: None,
            },
            cx,
            |_, _, _| {},
        ),
    };
    if used == 0 {
        return run(window, cx);
    }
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
    let question = Question {
        title: i18n::text_with(title, "name", name, cx),
        text: i18n::text_counted(text, used, cx),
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
            .children(self.written.any_problem().map(Problem::new))
            .child(new)
    }
}
