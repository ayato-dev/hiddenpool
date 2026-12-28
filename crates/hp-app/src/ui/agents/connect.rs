//! Lets an agent in. One press does all of it: the agent gets its key, and its program finds the
//! way in its own settings. Whoever wants to do that with their own hands gets the text for it;
//! the key in it is shown only there and only once.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, ElementId, InteractiveElement as _,
    IntoElement as _, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, px,
};
use hp_domain::AgentId;
use hp_domain::agent::{AgentCard, Rights};
use hp_domain::command::agents::{AgentCreate, AgentList, AgentRenew, NewKey};
use hp_domain::command::{Command, Request};
use hp_domain::profile::AgentName;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::spoken;
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, tokens};

use super::programs;
use crate::connect::{Program, Recipe, Spot, Trouble};
use crate::ui::exchange;
use crate::ui::{Ui, card, i18n, window};

/// What follows when the agent is in: the window about it.
pub type Joined = Rc<dyn Fn(AgentId, &mut App)>;

/// Ends when the program knows the way in, or when the person has been told why it does not.
pub type Joining = Task<Option<AgentId>>;

/// The agent of this program, when there is one already.
pub fn known(program: Program, cx: &App) -> Option<AgentCard> {
    let agents = &Ui::global(cx).agents.read(cx).list().agents;
    let mut its = agents.iter();
    its.find(|agent| program != Program::Other && Program::of(agent.name.as_str()) == program)
        .cloned()
}

/// Connects the program. An agent it has already gets a new key and keeps its rights.
pub fn join(program: Program, cx: &mut App) -> Joining {
    if let Some(agent) = known(program, cx) {
        return renew(agent.id, program, cx);
    }
    let new = create(program, cx);
    write_down(program, new, cx)
}

/// Another key for the agent, and its program learns it.
pub fn renew(id: AgentId, program: Program, cx: &mut App) -> Joining {
    let new = new_key(AgentRenew { agent_id: id }, cx);
    write_down(program, new, cx)
}

/// Lets a new agent in and shows what to tell its program.
pub fn by_hand(program: Program, cx: &mut App) -> Joining {
    let new = create(program, cx);
    cx.spawn(async move |cx| {
        let new = new.await?;
        cx.update(|cx| window::with_window(cx, |window, cx| show(&new, window, cx)));
        None
    })
}

/// The agent is called after its program, with a number when there is one already.
fn create(program: Program, cx: &mut App) -> Task<Option<NewKey>> {
    let Ok(wanted) = AgentName::new(&programs::name(program, cx)) else {
        return Task::ready(None);
    };
    let agents = &Ui::global(cx).agents.read(cx).list().agents;
    let name = wanted.unless_taken(|key| agents.iter().any(|agent| agent.name.key() == key));
    let rights = Rights::default();
    new_key(AgentCreate { name, rights }, cx)
}

/// Asks for a key. A refusal is told at once.
fn new_key<R>(request: R, cx: &mut App) -> Task<Option<NewKey>>
where
    R: Request<Output = NewKey> + Into<Command>,
{
    let answer = Ui::global(cx).core.call(request);
    cx.spawn(async move |cx| {
        let answer = answer.await;
        cx.update(|cx| match answer {
            Ok(new) => {
                let agents = Ui::global(cx).agents.clone();
                agents.update(cx, |agents, cx| agents.learn(new.agent.clone(), cx));
                Some(new)
            }
            Err(error) => {
                exchange::refuse(&error, cx);
                None
            }
        })
    })
}

fn write_down(program: Program, new: Task<Option<NewKey>>, cx: &mut App) -> Joining {
    cx.spawn(async move |cx| {
        let new = new.await?;
        let work = cx.update(|cx| {
            let ui = Ui::global(cx);
            let way = programs::way(ui.agents.read(cx).list(), &new.key);
            let places = ui.places.clone();
            cx.background_spawn(async move { program.connect(&places, &way) })
        });
        let Err(left) = work.await else {
            return Some(new.agent.id);
        };
        tracing::warn!(error = %left, ?program, "a program is not connected");
        let trouble = match left.why {
            // Nobody has promised anything about it.
            Trouble::NotHere => None,
            Trouble::Unclear => Some("agents.not_written.unclear"),
            Trouble::Unreadable(_) => Some("agents.not_written.unreadable"),
            Trouble::Disk(_) => Some("agents.not_written.disk"),
        };
        cx.update(|cx| {
            let trouble = trouble.map(|key| i18n::text(key, cx));
            window::with_window(cx, |window, cx| {
                tell(&new, trouble, left.by_hand, window, cx);
            });
        });
        None
    })
}

/// Forgets an agent in the settings of its program, and tells where its entry has stayed.
pub fn forget(card: &AgentCard, cx: &mut App) {
    let ui = Ui::global(cx);
    let agents = ui.agents.read(cx).list().agents.iter();
    let stayed = agents.filter(|agent| agent.id != card.id);
    let stayed: Vec<_> = stayed.map(|agent| agent.hint.clone()).collect();
    let (program, hint) = (Program::of(card.name.as_str()), card.hint.clone());
    let places = ui.places.clone();
    let left = cx.background_spawn(async move { program.disconnect(&places, &hint, &stayed) });
    cx.spawn(async move |cx| {
        let left = left.await;
        if left.is_empty() {
            return;
        }
        let files = left.iter().map(|file| file.display().to_string());
        let files = files.collect::<Vec<_>>().join("\n");
        cx.update(|cx| {
            let text = i18n::text_with("agents.stays", "files", &files, cx);
            window::tell_error(&text, cx);
        });
    })
    .detach();
}

/// Programs that start ours find it again when it has moved since the last time.
pub fn lead_again(cx: &App) {
    let ui = Ui::global(cx);
    let (list, places) = (ui.core.call(AgentList {}), ui.places.clone());
    let work = async move {
        let Ok(list) = list.await else { return };
        for agent in &list.agents {
            let program = Program::of(agent.name.as_str());
            program.lead_again(&places, &agent.hint, |key| programs::way(&list, key));
        }
    };
    cx.background_spawn(work).detach();
}

/// What to put where, for whoever does it with their own hands.
pub fn show(new: &NewKey, window: &mut Window, cx: &mut App) {
    let ui = Ui::global(cx);
    let way = programs::way(ui.agents.read(cx).list(), &new.key);
    let recipes = Program::of(new.agent.name.as_str()).by_hand(&ui.places, &way);
    tell(new, None, recipes, window, cx);
}

/// `trouble`: why the program could not do it by itself.
fn tell(
    new: &NewKey,
    trouble: Option<SharedString>,
    recipes: Vec<Recipe>,
    window: &mut Window,
    cx: &mut App,
) {
    let name = new.agent.name.to_string();
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = i18n::text_with("agents.connect", "name", &name, cx);
        let done = Action::new(
            "recipe-done",
            i18n::text("agents.done", cx),
            ActionLook::Quiet,
            gpui_kit::Window::close_dialog,
        );
        // The only text is what the window is for; of several each has a button of its own.
        let copy = match &recipes[..] {
            [only] => Some(copy("recipe-copy", only, ActionLook::Main, cx)),
            _ => None,
        };
        let trouble = trouble.clone().map(|trouble| card::words(trouble, cx));
        dialog::titled(dialog, title, metrics::WINDOW_WIDE, cx).child(
            Contents::new()
                .children(trouble)
                .children(blocks(&recipes, cx))
                .child(card::words(i18n::text("agents.once", cx), cx))
                .buttons(std::iter::once(done).chain(copy)),
        )
    });
}

fn copy(id: impl Into<ElementId>, recipe: &Recipe, look: ActionLook, cx: &App) -> Action {
    let text = recipe.text.clone();
    let copy = move |window: &mut Window, cx: &mut App| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        let text = i18n::text("agents.copied", cx);
        toast::show(ToastKind::Info, text, None, window, cx);
    };
    Action::new(id, i18n::text("agents.copy", cx), look, copy).icon(Icon::Copy)
}

/// Every text below the words about its place. The place of several versions is told once.
fn blocks(recipes: &[Recipe], cx: &App) -> Vec<AnyElement> {
    // All of them are in sight at once, with what is below.
    let height = px(match recipes.len() {
        1 => 260.,
        2 => 140.,
        _ => 110.,
    });
    let mut blocks = Vec::new();
    let mut told = None;
    for (ix, recipe) in recipes.iter().enumerate() {
        let place = match &recipe.spot {
            Spot::Terminal => i18n::text("agents.recipe.terminal", cx),
            Spot::File(file) => {
                let file = file.display().to_string();
                i18n::text_with("agents.recipe.file", "file", &file, cx)
            }
            Spot::Program => i18n::text("agents.recipe.other", cx),
        };
        let place = card::words(place, cx);
        let head = match recipe.version {
            Some(version) => {
                if told.replace(&recipe.spot) != Some(&recipe.spot) {
                    blocks.push(place.into_any_element());
                }
                div().text_role(TextRole::BodyStrong).child(spoken(version))
            }
            None => place,
        };
        let copy = (recipes.len() > 1)
            .then(|| copy(("recipe-copy", ix), recipe, ActionLook::Quiet, cx).small());
        let head = div()
            .flex()
            .items_center()
            .gap(metrics::GAP)
            .child(head.flex_1().min_w_0())
            .children(copy);
        let text = card::note(recipe.text.clone(), cx)
            .id(("recipe", ix))
            .max_h(height)
            .overflow_y_scroll()
            .text_role(TextRole::Mono)
            .text_color(tokens(cx).text.primary);
        let block = div().flex().flex_col().flex_none().gap(metrics::PART_SPACE);
        blocks.push(block.child(head).child(text).into_any_element());
    }
    blocks
}

/// For pictures.
#[cfg(feature = "test-support")]
pub fn pretend_new_key(window: &mut Window, cx: &mut App) {
    let agent = Ui::global(cx)
        .agents
        .read(cx)
        .list()
        .agents
        .first()
        .cloned();
    if let Some(agent) = agent {
        let key = format!("hpmcp_{}", "Xk7Qp2Lm9".repeat(5));
        show(&NewKey { agent, key }, window, cx);
    }
}
