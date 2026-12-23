//! The ground under the chosen one of several things in a row. It slides to the next one
//! instead of jumping there, so the eye sees what has changed.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Div, ElementId, IntoElement, Pixels, Styled as _, Window, canvas, div, px,
};

use crate::motion::travel;

/// Where the things lay when they were last drawn.
#[derive(Default)]
struct Places {
    /// The left edge of the first of them in the window.
    origin: Pixels,
    /// The distance of each from the first, and its width.
    spots: Vec<(Pixels, Pixels)>,
}

impl Places {
    /// Tells whether something has moved among them.
    fn note(&mut self, ix: usize, bounds: Bounds<Pixels>) -> bool {
        if ix == 0 {
            self.origin = bounds.left();
        }
        if self.spots.len() <= ix {
            self.spots.resize(ix + 1, Default::default());
        }
        let spot = (bounds.left() - self.origin, bounds.size.width);
        std::mem::replace(&mut self.spots[ix], spot) != spot
    }
}

pub(super) struct Slide {
    id: ElementId,
    places: Rc<RefCell<Places>>,
}

impl Slide {
    pub(super) fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Self {
        let places = window.use_keyed_state((id.clone(), "places"), cx, |_, _| Rc::default());
        Self {
            id: id.clone(),
            places: Rc::clone(places.read(cx)),
        }
    }

    /// Goes into the thing `ix` and learns where it is.
    pub(super) fn spot(&self, ix: usize) -> impl IntoElement + use<> {
        let places = Rc::clone(&self.places);
        let learn = move |bounds, window: &mut Window, _: &mut App| {
            if places.borrow_mut().note(ix, bounds) {
                window.on_next_frame(|window, _| window.refresh());
            }
        };
        canvas(learn, |_, (), _, _| {}).absolute().size_full()
    }

    /// The ground on its way to the thing `ix`, `inset` from the edges of the row. There is
    /// none until the row has been drawn once.
    pub(super) fn mark(
        &self,
        ix: Option<usize>,
        inset: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let (left, width) = *self.places.borrow().spots.get(ix?)?;
        let left = travel(&self.id, "left", left / px(1.), window, cx);
        let width = travel(&self.id, "width", width / px(1.), window, cx);
        let mark = div().absolute().top(inset).bottom(inset);
        Some(mark.left(inset + px(left)).w(px(width)))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, size};

    use super::*;

    #[test]
    fn a_row_that_moves_as_a_whole_has_not_changed() {
        let at = |left: f32, width: f32| Bounds {
            origin: point(px(left), px(0.)),
            size: size(px(width), px(40.)),
        };
        let mut places = Places::default();
        assert!(places.note(0, at(100., 50.)) && places.note(1, at(153., 80.)));
        assert!(!places.note(0, at(60., 50.)) && !places.note(1, at(113., 80.)));
        assert_eq!(places.spots[1], (px(53.), px(80.)));
        assert!(places.note(0, at(60., 58.)) && places.note(1, at(121., 80.)));
    }
}
