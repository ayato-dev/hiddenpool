//! Movement (07 §16.11): three paces and one curve for everything that moves. Whoever has
//! turned animations off in Windows sees none here either.

use std::time::Duration;

use gpui_kit::base::{Easing, Presence, Transition, transition};
use gpui_kit::{App, ElementId, Hsla, Styled, Window, px};

/// The pointer and a press.
pub(crate) const FAST: Duration = Duration::from_millis(120);
/// What changes beside them: a tab, a switch, a tick.
pub(crate) const CALM: Duration = Duration::from_millis(220);
/// What fills the window: a page, a window in the middle.
const SLOW: Duration = Duration::from_millis(320);

const CURVE: Easing = Easing::CubicBezier {
    x1: 0.2,
    y1: 0.8,
    x2: 0.2,
    y2: 1.,
};

pub(crate) fn pace(duration: Duration) -> Transition {
    Transition::new(duration).easing(CURVE)
}

/// A colour on its way to `target`. `channel` tells the colours of one element apart.
pub(crate) fn shade(
    id: &ElementId,
    channel: &'static str,
    target: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Hsla {
    transition((id.clone(), channel), target, pace(FAST), window, cx)
}

/// A number on its way to `target`.
pub(crate) fn travel(
    id: &ElementId,
    channel: &'static str,
    target: f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    transition((id.clone(), channel), target, pace(CALM), window, cx)
}

/// How far an element that has just come is: from 0 to 1.
#[must_use]
pub fn arrival(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> f32 {
    let id = ElementId::NamedChild(std::sync::Arc::new(id.into()), "arrival".into());
    Presence::new(id, true)
        .transition(pace(SLOW))
        .sample(window, cx)
        .progress
}

/// Lets an element fade in and rise to its place.
#[must_use]
pub fn arrive<E: Styled>(
    element: E,
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> E {
    let arrived = arrival(id, window, cx);
    element
        .relative()
        .top(px(10. * (1. - arrived)))
        .opacity(arrived)
}
