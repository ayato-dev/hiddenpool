//! Pictures or colours side by side, one of which is chosen. Arrow keys walk them, `Tab` stops
//! once, and each has a name for those who do not see it.

use std::rc::Rc;

use gpui_kit::base::{Radio, RadioGroup};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, Axis, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};

use super::Callback;
use super::feedback::{Hover, focus_of, focus_ring};
use crate::motion::shade;
use crate::tokens;

/// One picture.
pub struct Exhibit {
    name: SharedString,
    picture: AnyElement,
    radius: Pixels,
    chosen: bool,
    on_choose: Callback,
}

impl Exhibit {
    /// `radius` is that of the corners of the picture: the frame of the chosen one goes along
    /// them.
    pub fn new(
        name: impl Into<SharedString>,
        picture: impl IntoElement,
        radius: Pixels,
        chosen: bool,
        on_choose: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            picture: picture.into_any_element(),
            radius,
            chosen,
            on_choose: Rc::new(on_choose),
        }
    }

    fn render(self, id: ElementId, window: &mut Window, cx: &mut App) -> AnyElement {
        let t = tokens(cx);
        let radius = self.radius;
        let hover = Hover::of(&id, window, cx);
        let focus = focus_of(&id, window, cx);
        let ring = focus_ring(&focus, radius, window, cx);
        let shares = if self.chosen { [1.; 3] } else { [0., 0.3, 0.6] };
        let frame = hover.choose(shares.map(|share| t.accent.fill.opacity(share)), cx);
        let frame = shade(&id, "frame", frame, window, cx);
        let (on_choose, hint, selector) = (self.on_choose, self.name.clone(), id.to_string());
        let radio = Radio::new(id)
            .checked(self.chosen)
            .accessibility_label(self.name)
            .track_focus(&focus)
            .on_change(move |_, _, window, cx| on_choose(window, cx))
            .relative()
            .flex()
            .flex_none()
            .rounded(radius)
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            .child(
                div()
                    // How a test finds what to press; nothing outside the tests.
                    .debug_selector(move || selector)
                    .child(self.picture),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .border(px(3.))
                    .border_color(frame),
            )
            .children(ring);
        hover.track(radio).into_any_element()
    }
}

#[derive(IntoElement)]
pub struct Gallery {
    id: SharedString,
    name: SharedString,
    exhibits: Vec<Exhibit>,
}

impl Gallery {
    /// `name` is what a screen reader calls the whole of it.
    pub fn new(
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        exhibits: impl IntoIterator<Item = Exhibit>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            exhibits: exhibits.into_iter().collect(),
        }
    }
}

impl RenderOnce for Gallery {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let exhibits: Vec<AnyElement> = self
            .exhibits
            .into_iter()
            .enumerate()
            .map(|(ix, exhibit)| {
                let id = ElementId::NamedInteger(id.clone(), ix as u64);
                exhibit.render(id, window, cx)
            })
            .collect();
        RadioGroup::new((ElementId::from(id), "group"))
            .axis(Axis::Horizontal)
            .aria_label(self.name)
            .flex()
            .flex_wrap()
            .gap(px(16.))
            .children(exhibits)
    }
}
