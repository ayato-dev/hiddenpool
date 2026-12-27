//! The buttons of HiddenPool (07 §19): words, and an icon before them.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Button;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _, Window, div,
    px, relative,
};

use super::Callback;
use super::feedback::{Grounds, Hover, focus_of, focus_ring};
use crate::motion::{shade, stride, travel};
use crate::{Glyph, Icon, Spinner, TextRole, TextStyled as _, Tokens, metrics, tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionLook {
    /// The one thing to press on a page or in a window.
    Main,
    /// Everything else, on an island.
    Quiet,
    /// Everything else, on the ground between the islands.
    Raised,
    /// Everything else, on something that has the ground of a field itself.
    Nested,
    /// It costs the person something, and they should see it before they press.
    Warning,
}

impl ActionLook {
    /// Left alone, under the pointer and pressed.
    pub(super) fn grounds(self, t: &Tokens) -> Grounds {
        match self {
            Self::Main => t.accent.grounds(),
            Self::Quiet => [t.bg.field, t.bg.hover, t.bg.pressed],
            Self::Raised => [t.bg.island, t.bg.field, t.bg.hover],
            Self::Nested => [t.bg.island, t.bg.hover, t.bg.pressed],
            Self::Warning => {
                let over = |share| t.signal.bg.blend(t.signal.fg.opacity(share));
                [t.signal.bg, over(0.12), over(0.2)]
            }
        }
    }

    fn ink(self, t: &Tokens) -> Hsla {
        match self {
            Self::Main => t.accent.on,
            Self::Quiet | Self::Raised | Self::Nested => t.text.primary,
            Self::Warning => t.signal.fg,
        }
    }
}

/// The line a button becomes while its work goes on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkLine {
    /// The work goes on now. Before and after that the button is a button.
    pub is_shown: bool,
    /// How much is done, from 0 to 1. `None`: nobody can tell.
    pub share: Option<f32>,
}

impl WorkLine {
    /// It stands alone in its window, so it is thicker than other lines.
    const HEIGHT: Pixels = px(10.);

    /// How much of the button `id` has become a line, from 0 to 1.
    fn progress(self, id: &ElementId, window: &mut Window, cx: &mut App) -> f32 {
        let target = if self.is_shown { 1. } else { 0. };
        stride(id.clone(), "line", target, window, cx)
    }

    /// What is done, or a piece that wanders along the line when nobody can tell.
    fn filling(
        self,
        id: &ElementId,
        radius: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        const PIECE: f32 = 0.3;
        const WAY: Duration = Duration::from_millis(1500);
        let ink = tokens(cx).accent.fill;
        let filling = div().absolute().top_0().h_full().rounded(radius).bg(ink);
        let Some(share) = self.share else {
            return filling
                .w(relative(PIECE))
                .with_animation("wanders", Animation::new(WAY).repeat(), |piece, passed| {
                    // There and back, slower at the ends.
                    let place = 0.5 - 0.5 * (passed * std::f32::consts::TAU).cos();
                    piece.left(relative(place * (1. - PIECE)))
                })
                .into_any_element();
        };
        let share = travel(id, "share", share, window, cx);
        filling.left_0().w(relative(share)).into_any_element()
    }
}

/// Whether a button can be pressed now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    /// What it was pressed for is being done.
    Busy,
    /// Something else has to be over first.
    Off,
}

/// As wide as its words, unless it is told to fill its parent.
#[derive(IntoElement)]
pub struct Action {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    look: ActionLook,
    small: bool,
    wide: bool,
    line: Option<WorkLine>,
    state: State,
    on_press: Callback,
}

impl Action {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        look: ActionLook,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            look,
            small: false,
            wide: false,
            line: None,
            state: State::Ready,
            on_press: Rc::new(on_press),
        }
    }

    /// Before the label.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// For a button among other things in a row.
    #[must_use]
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// Takes all the width its parent has left.
    #[must_use]
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// What it was pressed for is being done: a ring turns in place of the words, and it cannot
    /// be pressed again. The button keeps its size.
    #[must_use]
    pub fn busy(mut self, is_busy: bool) -> Self {
        if is_busy {
            self.state = State::Busy;
        }
        self
    }

    /// Pale and deaf while something else has to be over first.
    #[must_use]
    pub fn enabled(mut self, is_enabled: bool) -> Self {
        if !is_enabled {
            self.state = State::Off;
        }
        self
    }

    /// Shows its own work: the button shrinks to a line that fills up, and grows back when the
    /// work is over. Its parent keeps the height for it.
    #[must_use]
    pub fn line(mut self, line: WorkLine) -> Self {
        self.line = Some(line);
        self
    }
}

impl RenderOnce for Action {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let (height, side, radius) = if self.small {
            (
                metrics::CONTROL_SMALL,
                metrics::FIELD_SPACE,
                metrics::RADIUS_SMALL,
            )
        } else {
            (metrics::CONTROL, px(20.), metrics::RADIUS)
        };
        let is_line = self.line.is_some_and(|line| line.is_shown);
        let lineness = self
            .line
            .map_or(0., |line| line.progress(&self.id, window, cx));
        let height = height + (WorkLine::HEIGHT - height) * lineness;
        let radius = radius.min(height / 2.);
        let filling = self
            .line
            .filter(|_| lineness > 0.)
            .map(|line| line.filling(&self.id, radius, window, cx));
        let background = if self.state != State::Ready {
            self.look.grounds(t)[0]
        } else if is_line {
            t.bg.hover
        } else {
            hover.choose(self.look.grounds(t), cx)
        };
        let background = shade(&self.id, "ground", background, window, cx);
        let ring = focus_ring(&focus, radius, window, cx);
        let on_press = self.on_press;
        let name = self.id.to_string();
        hover
            .track(Button::new(self.id).track_focus(&focus))
            .accessibility_label(self.label.clone())
            .disabled(is_line || self.state != State::Ready)
            .when(self.state == State::Off, |this| this.opacity(0.5))
            .on_click(move |event, window, cx| {
                // The second half of a double click would undo the first, or do it twice.
                if event.click_count() < 2 {
                    on_press(window, cx);
                }
            })
            .relative()
            .h(height)
            .rounded(radius)
            .bg(background)
            .map(|this| {
                if self.wide {
                    this.flex_1().min_w_0()
                } else {
                    this.flex_none()
                }
            })
            .children(filling)
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || name)
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .px(side)
                    .text_role(TextRole::BodyStrong)
                    .text_color(self.look.ink(t))
                    .when(self.state == State::Busy, |this| this.opacity(0.))
                    // Gone before the line is too thin for words.
                    .when(lineness > 0., |this| {
                        this.opacity((1. - 2.5 * lineness).max(0.))
                    })
                    .children(self.icon.map(|icon| Glyph::new(icon, px(18.))))
                    // Words never leave their button.
                    .child(div().min_w_0().truncate().child(self.label)),
            )
            .children((self.state == State::Busy).then(|| {
                let ring = div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center();
                ring.text_color(self.look.ink(t))
                    .child(Spinner::new(px(18.)))
            }))
            .children(ring)
    }
}
