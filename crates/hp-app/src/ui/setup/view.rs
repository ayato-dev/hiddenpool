//! How the window of the installer looks. Nothing in it jumps: the words change places, the
//! question folds away, and the button becomes the line that fills up.

use gpui_kit::{
    AnyElement, App, Context, Div, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, Window, div, px,
};
use hp_ui::components::action::{Action, ActionLook, WorkLine};
use hp_ui::components::check::CheckRow;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::pool::Pool;
use hp_ui::components::spoken;
use hp_ui::components::window_bar::drags_window;
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, motion, tokens};

use super::words::{Kind, Text};
use super::{Setup, Stage};
use crate::ui::i18n;

const TEXT_WIDTH: Pixels = px(600.);
/// As wide as the pool: the usual path fits.
const FOLDER_WIDTH: Pixels = px(604.);
const DATA_WIDTH: Pixels = px(500.);
const BUTTON_WIDTH: Pixels = px(320.);
/// Between the parts, from the top to the bottom.
const GAP: f32 = 24.;

/// Heights of what comes and goes, for the rest to make room by and by.
const LINE_HEIGHT: f32 = 22.;
const FOLDER_HEIGHT: f32 = 48.;
const DATA_HEIGHT: f32 = 64.;
const PROBLEM_HEIGHT: f32 = 28.;

fn draw_title(title: &SharedString, _: &App) -> Div {
    div()
        .text_center()
        .text_role(TextRole::Title)
        .child(spoken(title.clone()))
}

/// Each line takes one line: of a path too long for it both ends are shown.
fn draw_text(text: &Text, cx: &App) -> Div {
    let t = tokens(cx);
    let (role, color) = match text.kind {
        Kind::Plain => (TextRole::Body, t.text.secondary),
        Kind::Warning => (TextRole::Body, t.signal.fg),
        Kind::Percent => (TextRole::Heading, t.text.primary),
    };
    let lines = text.words.lines().map(|line| {
        div()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_middle()
            .child(spoken(line.to_owned()))
    });
    div()
        .mx_auto()
        .max_w(TEXT_WIDTH)
        .text_center()
        .text_role(role)
        .even_digits()
        .text_color(color)
        .children(lines)
}

impl Setup {
    fn words_view(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.text.now().as_ref();
        let lines = text.map_or(0, |text| text.words.lines().count());
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        let lines = lines as f32;
        let height = motion::stride("setup-text", "height", lines * LINE_HEIGHT, window, cx);
        let title = self.title.show("setup-title", draw_title, window, cx);
        let draw = |text: &Option<Text>, cx: &App| {
            let text = text.as_ref();
            text.map_or_else(div, |text| draw_text(text, cx))
        };
        let text = self.text.show("setup-text", draw, window, cx);
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .mt(px(GAP))
            .child(title)
            .child(text.h(px(height)))
    }

    /// Where the program goes, or what goes with it. It folds away when the work begins.
    fn choice_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (width, full) = if self.is_removal() {
            (DATA_WIDTH, DATA_HEIGHT)
        } else {
            (FOLDER_WIDTH, FOLDER_HEIGHT)
        };
        let target = match (self.stage, &self.problem) {
            _ if !self.has_choice() => 0.,
            (Stage::Asks, None) => GAP + full,
            (Stage::Asks, Some(_)) => GAP + full + PROBLEM_HEIGHT,
            _ => 0.,
        };
        let height = motion::stride("setup-choice", "height", target, window, cx);
        if height <= 0. {
            return None;
        }
        let choice = if self.is_removal() {
            self.data_view(cx)
        } else {
            self.folder_view(cx)
        };
        let folded = div()
            .flex_none()
            .w(width)
            .h(px(height))
            .overflow_hidden()
            .opacity((height / (GAP + full)).min(1.))
            .pt(px(GAP))
            .child(choice);
        Some(folded.into_any_element())
    }

    fn data_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let this = cx.entity();
        let label = i18n::text("removal.with_data", cx);
        let change = move |is_on, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.take_data_too(is_on, cx));
        };
        let about = div()
            .child(div().text_role(TextRole::Body).child(label.clone()))
            .child(
                div()
                    .text_role(TextRole::Small)
                    .text_color(t.text.tertiary)
                    .child(spoken(i18n::text("removal.for_good", cx))),
            );
        CheckRow::new("setup-with-data", label, self.with_data, change)
            .child(about)
            .into_any_element()
    }

    fn folder_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let this = cx.entity();
        let other = Action::new(
            "setup-folder",
            i18n::text("setup.change_folder", cx),
            ActionLook::Nested,
            move |_, cx| this.update(cx, |_, cx| Self::choose_folder(cx)),
        );
        let line = div()
            .flex()
            .items_center()
            .h(px(FOLDER_HEIGHT))
            .gap(px(12.))
            .pl(metrics::FIELD_SPACE)
            .pr(metrics::TRACK_SPACE)
            .rounded(metrics::RADIUS)
            .bg(t.bg.field)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(TextRole::Small)
                    .text_color(t.text.secondary)
                    .child(spoken(self.folder().display().to_string())),
            )
            .child(other.small());
        let problem = self.problem.clone().map(|problem| {
            div()
                .pt(metrics::LINE_SPACE)
                .pl(metrics::FIELD_SPACE)
                .text_role(TextRole::Small)
                .text_color(t.signal.fg)
                .child(spoken(problem))
        });
        div().child(line).children(problem).into_any_element()
    }

    fn button_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = match self.stage {
            Stage::Asks if self.with_data => ActionLook::Warning,
            _ => ActionLook::Main,
        };
        let line = WorkLine {
            is_shown: matches!(self.stage, Stage::Waits | Stage::Works),
            share: self.share(),
        };
        let this = cx.entity();
        let button = Action::new("setup-main", self.label.clone(), look, move |window, cx| {
            this.update(cx, |this, cx| this.press(window, cx));
        });
        div()
            .flex()
            .flex_none()
            .items_center()
            .w(BUTTON_WIDTH)
            .h(metrics::CONTROL)
            .mt(px(GAP))
            .child(button.wide().line(line))
    }

    fn cross_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let target = if self.stage == Stage::Works { 0. } else { 1. };
        let shown = motion::stride("setup-close", "shown", target, window, cx);
        let this = cx.entity();
        let name = i18n::text("window.close", cx);
        let close = IconButton::new("setup-close", Icon::Close, name, move |window, cx| {
            this.read(cx).close(window);
        });
        (shown > 0.).then(|| {
            div()
                .absolute()
                .top(px(14.))
                .right(px(14.))
                .opacity(shown)
                .child(close.small().last())
        })
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let strip = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(metrics::CAPTION);
        let island = div()
            .relative()
            .flex()
            .flex_1()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(metrics::RADIUS_ISLAND)
            .bg(t.bg.island)
            .child(drags_window(strip))
            .child(Pool::new(self.awake()).mood(self.mood()))
            .child(self.words_view(window, cx))
            .children(self.choice_view(window, cx))
            .child(self.button_view(cx))
            .children(self.cross_view(window, cx));
        div()
            .size_full()
            .flex()
            .p(metrics::GAP)
            .bg(t.bg.ground)
            .text_color(t.text.primary)
            .child(island)
    }
}
