//! Movement (07 §16.11): three paces and one curve for everything that moves. Whoever has
//! turned animations off in Windows sees none here either.

use std::time::Duration;

use gpui_kit::base::{Easing, Presence, Timing, Transition, transition};
use gpui_kit::{App, ElementId, Hsla, Styled, Window, px};

/// The pointer and a press.
pub(crate) const FAST: Duration = Duration::from_millis(120);
/// What changes beside them: a tab, a switch, a tick.
pub(crate) const CALM: Duration = Duration::from_millis(220);
/// What fills the window: a page, a window in the middle.
pub(crate) const SLOW: Duration = Duration::from_millis(320);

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

/// [`travel`] for what changes a whole window, such as the height of a part of it.
#[must_use]
pub fn stride(
    id: impl Into<ElementId>,
    channel: &'static str,
    target: f32,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    transition((id.into(), channel), target, pace(SLOW), window, cx)
}

/// The way from 0 to 1 along the curve, `elapsed` after its start. For things that keep the
/// time themselves, because many of them move together.
pub(crate) fn way(elapsed: Duration, duration: Duration) -> f32 {
    let timing = Timing::new(duration).ease(CURVE);
    timing.sample(elapsed).directed_progress
}

/// The height of a hop, `elapsed` after it has begun: up to 1 and down to 0, as things fly.
pub(crate) fn hop(elapsed: Duration, duration: Duration) -> f32 {
    let passed = Timing::new(duration).sample(elapsed).directed_progress;
    4. * passed * (1. - passed)
}

fn arrival_id(id: impl Into<ElementId>) -> ElementId {
    ElementId::NamedChild(std::sync::Arc::new(id.into()), "arrival".into())
}

/// How far an element that has just come is: from 0 to 1.
#[must_use]
pub fn arrival(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> f32 {
    Presence::new(arrival_id(id), true)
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

/// Lets an element that has gone fade out where it stood. `id` is the one it has arrived with.
/// `None`: there is nothing left of it.
#[must_use]
pub fn leave<E: Styled>(
    element: E,
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> Option<E> {
    let left = Presence::new(arrival_id(id), false)
        .transition(pace(FAST))
        .sample(window, cx);
    left.should_render().then(|| element.opacity(left.progress))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hop_starts_and_ends_on_the_ground() {
        let hop = |millis| hop(Duration::from_millis(millis), Duration::from_millis(300));
        assert_eq!([0, 150, 300, 900].map(hop), [0., 1., 0., 0.]);
        assert!(hop(75) > 0.7 && hop(75) < 0.8);
    }

    #[test]
    fn a_way_is_walked_once() {
        let way = |millis| way(Duration::from_millis(millis), CALM);
        assert_eq!([0, 220, 900].map(way), [0., 1., 1.]);
        assert!(way(60) > 0.5, "most of it at the beginning");
    }
}
