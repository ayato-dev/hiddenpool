//! The dialog with the list of groups or of stages: one place to add, rename, recolour, move
//! and delete (07 §3.5, §3.17). Every change applies at once.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};
use hp_domain::command::profiles::{
    GroupCreate, GroupDelete, GroupUpdate, StageCreate, StageDelete, StageUpdate,
};
use hp_domain::error::CommandError;
use hp_domain::profile::{GroupName, LabelColor, StageName};
use hp_domain::text::TextProblem;
use hp_domain::{GroupId, StageId};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog;
use hp_ui::components::form::TextField;
use hp_ui::components::icon_cell::IconCell;
use hp_ui::components::menu::MenuCell;
use hp_ui::components::swatch;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::store::{Changed, Lists, ProfilesStore};
use super::{entries, explain_text, label_color, send};
use crate::ui::confirm::{self, Question};
use crate::ui::{Ui, i18n, window};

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
    saved_name: String,
    /// How many profiles it has.
    used: usize,
    _subscription: Subscription,
}

struct Labels {
    list: List,
    store: Entity<ProfilesStore>,
    rows: Vec<Row>,
    /// The name of the next one.
    new: Entity<InputState>,
    problem: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

pub fn open(list: List, window: &mut Window, cx: &mut App) {
    let labels = cx.new(|cx| Labels::new(list, window, cx));
    let first_field = labels.read(cx).new.clone();
    let title = i18n::text(
        match list {
            List::Groups => "groups.title",
            List::Stages => "stages.title",
        },
        cx,
    );
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog::titled(dialog, title.clone(), metrics::DIALOG, cx).child(labels.clone())
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    first_field.update(cx, |field, cx| field.focus(window, cx));
}

/// What the lists have to say about one kind of label.
fn read(list: List, lists: &Lists) -> Vec<(Id, String, LabelColor, usize)> {
    match list {
        List::Groups => lists
            .groups
            .iter()
            .map(|group| {
                let used = lists.profiles.iter();
                let used = used.filter(|card| card.group_id == Some(group.id)).count();
                (
                    Id::Group(group.id),
                    group.name.to_string(),
                    group.color,
                    used,
                )
            })
            .collect(),
        List::Stages => lists
            .stages
            .iter()
            .map(|stage| {
                let used = lists.profiles.iter();
                let used = used.filter(|card| card.stage_id == Some(stage.id)).count();
                (
                    Id::Stage(stage.id),
                    stage.name.to_string(),
                    stage.color,
                    used,
                )
            })
            .collect(),
    }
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
            cx.subscribe_in(&new, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.add(window, cx);
                }
            }),
        ];
        let mut labels = Self {
            list,
            store,
            rows: Vec::new(),
            new,
            problem: None,
            _subscriptions: subscriptions,
        };
        labels.fill(window, cx);
        labels
    }

    /// Follows the core and keeps the fields of the rows that are still there.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.rows);
        for (id, name, color, used) in read(self.list, self.store.read(cx).lists()) {
            let kept = old
                .iter()
                .position(|row| row.id == id)
                .map(|ix| old.swap_remove(ix));
            let mut row = kept.unwrap_or_else(|| Self::row(id, &name, window, cx));
            if row.saved_name != name {
                let text = name.clone();
                row.name
                    .update(cx, |field, cx| field.set_value(text, window, cx));
            }
            row.saved_name = name;
            row.color = color;
            row.used = used;
            self.rows.push(row);
        }
        cx.notify();
    }

    fn row(id: Id, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let field = cx.new(|cx| InputState::new(window, cx).default_value(name.to_owned()));
        let subscription = cx.subscribe_in(&field, window, move |this, _, event, window, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                this.rename(id, window, cx);
            }
        });
        Row {
            id,
            color: LabelColor::default(),
            name: field,
            saved_name: name.to_owned(),
            used: 0,
            _subscription: subscription,
        }
    }

    fn rename(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|row| row.id == id) else {
            return;
        };
        let name = row.name.read(cx).value();
        if name.trim() == row.saved_name {
            return;
        }
        if name.trim().is_empty() {
            // An emptied name is a change of mind, not a wish for no name.
            let saved = row.saved_name.clone();
            row.name
                .update(cx, |field, cx| field.set_value(saved, window, cx));
            return;
        }
        let edit = Edit {
            name: Some(&name),
            ..Edit::default()
        };
        self.edit(id, &edit, cx);
    }

    fn edit(&mut self, id: Id, edit: &Edit<'_>, cx: &mut Context<Self>) {
        let Edit { name, color, order } = *edit;
        let refused = |problem: TextProblem| explain_text(problem, "form.name_empty", cx);
        match id {
            Id::Group(group_id) => match name.map(GroupName::new).transpose() {
                Ok(name) => self.call(
                    GroupUpdate {
                        group_id,
                        name,
                        color,
                        order,
                    },
                    cx,
                ),
                Err(problem) => self.problem = Some(refused(problem)),
            },
            Id::Stage(stage_id) => match name.map(StageName::new).transpose() {
                Ok(name) => self.call(
                    StageUpdate {
                        stage_id,
                        name,
                        color,
                        order,
                    },
                    cx,
                ),
                Err(problem) => self.problem = Some(refused(problem)),
            },
        }
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let refused = |problem: TextProblem| explain_text(problem, "form.name_empty", cx);
        match self.list {
            List::Groups => match GroupName::new(&name) {
                Ok(name) => self.call(GroupCreate { name, color }, cx),
                Err(problem) => {
                    self.problem = Some(refused(problem));
                    return cx.notify();
                }
            },
            List::Stages => match StageName::new(&name) {
                Ok(name) => self.call(StageCreate { name, color }, cx),
                Err(problem) => {
                    self.problem = Some(refused(problem));
                    return cx.notify();
                }
            },
        }
        self.new
            .update(cx, |field, cx| field.set_value("", window, cx));
    }

    /// Sends a change; a refusal is shown under the list.
    fn call<R>(&mut self, request: R, cx: &mut Context<Self>)
    where
        R: hp_domain::command::Request + Into<hp_domain::command::Command>,
    {
        self.problem = None;
        let answer = Ui::global(cx).core.call(request);
        cx.spawn(async move |this, cx| {
            let refused: Option<CommandError> = answer.await.err();
            // The dialog may be closed by now.
            let _ = this.update(cx, |this, cx| {
                this.problem = refused.map(|error| window::explain(&error, cx));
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
        let key = |part: &str| SharedString::from(format!("label-{ix}-{part}"));
        let recolor = this.clone();
        let colors = entries::colors(row.color, move |color, _, cx| {
            let edit = Edit {
                color: Some(color),
                ..Edit::default()
            };
            recolor.update(cx, |this, cx| this.edit(id, &edit, cx));
        });
        let mover = |part: &str, icon: Icon, name: &str, to: Option<usize>| {
            let this = this.clone();
            IconCell::new(key(part), icon, i18n::text(name, cx), move |_, cx| {
                let edit = Edit {
                    order: to,
                    ..Edit::default()
                };
                this.update(cx, |this, cx| this.edit(id, &edit, cx));
            })
            .enabled(to.is_some())
        };
        let below = (ix + 1 < self.rows.len()).then_some(ix + 1);
        let (used, name) = (row.used, row.saved_name.clone());
        div()
            .flex()
            .h(metrics::FORM_ROW)
            .border_b_1()
            .border_color(t.line.cell)
            .child(
                MenuCell::new(
                    key("color"),
                    i18n::text("form.color", cx),
                    swatch(label_color(row.color, cx)),
                    colors,
                )
                .size(px(60.), metrics::FORM_ROW - px(1.)),
            )
            .child(TextField::new(&row.name, i18n::text("form.name", cx)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .px(px(10.))
                    .text_role(TextRole::Caption)
                    .text_color(t.text.tertiary)
                    .child(i18n::number(used, cx)),
            )
            .child(mover("up", Icon::Up, "form.up", ix.checked_sub(1)))
            .child(mover("down", Icon::Down, "form.down", below))
            .child(IconCell::new(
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
        let t = tokens(cx);
        let this = cx.entity();
        let rows: Vec<_> = (0..self.rows.len())
            .map(|ix| self.row_element(ix, cx).into_any_element())
            .collect();
        div()
            .border_t_1()
            .border_color(t.line.cell)
            .child(
                div()
                    .id("labels")
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .children(self.problem.clone().map(|problem| {
                div()
                    .px(metrics::CELL)
                    .py(px(12.))
                    .text_role(TextRole::Small)
                    .text_color(t.signal.fg)
                    .child(problem)
            }))
            .child(
                div()
                    .flex()
                    .h(metrics::PAGE_BAR)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .pl(px(12.))
                            .child(TextField::new(&self.new, i18n::text("form.name", cx))),
                    )
                    .child(
                        Action::new(
                            "add-label",
                            i18n::text("form.add", cx),
                            ActionLook::Main,
                            move |window, cx| {
                                this.update(cx, |this, cx| this.add(window, cx));
                            },
                        )
                        .icon(Icon::Plus),
                    ),
            )
    }
}
