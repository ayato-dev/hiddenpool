//! Choosing the picture of a profile: what is on it and its colour.

use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};
use hp_domain::profile::{LabelColor, Picture as Chosen, Shape};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::gallery::{Exhibit, Gallery};
use hp_ui::{Picture, Portrait, metrics};

use super::{figure, label_color};
use crate::ui::i18n;

type OnChoose = Rc<dyn Fn(Option<Chosen>, &mut Window, &mut App)>;

/// Shows all pictures in the colour of the present one. `seed` is the id of the profile: beasts
/// have the same faces here as in the list. Every press counts at once.
pub fn open(
    seed: SharedString,
    present: Option<Chosen>,
    on_choose: impl Fn(Option<Chosen>, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let on_choose: OnChoose = Rc::new(on_choose);
    let present = Rc::new(std::cell::Cell::new(present));
    window.open_dialog(cx, move |dialog, _, cx| {
        let color = present
            .get()
            .map_or(LabelColor::Blue, |chosen| chosen.color);
        let choose = {
            let (present, on_choose) = (Rc::clone(&present), Rc::clone(&on_choose));
            move |chosen: Option<Chosen>, window: &mut Window, cx: &mut App| {
                present.set(chosen);
                on_choose(chosen, window, cx);
                window.refresh();
            }
        };
        let shapes = Shape::ALL.map(|shape| {
            let is_present = present.get().is_some_and(|chosen| chosen.shape == shape);
            let picture = Picture::chosen(figure(shape), label_color(color, cx), &seed);
            let name = i18n::text(shape_key(shape), cx);
            let choose = choose.clone();
            Exhibit::new(
                name,
                Portrait::new(picture, metrics::PICTURE_OFFERED),
                Portrait::radius(metrics::PICTURE_OFFERED),
                is_present,
                move |window, cx| choose(Some(Chosen { shape, color }), window, cx),
            )
        });
        let colors = LabelColor::ALL.map(|color| {
            let shape = present.get().map_or(Shape::Cat, |chosen| chosen.shape);
            let is_present = present.get().is_some_and(|chosen| chosen.color == color);
            let name = i18n::text(&format!("color.{}", color.as_str()), cx);
            let radius = metrics::CONTROL_SMALL / 2.;
            let sample = div()
                .size(metrics::CONTROL_SMALL)
                .rounded(radius)
                .bg(label_color(color, cx));
            let choose = choose.clone();
            Exhibit::new(name, sample, radius, is_present, move |window, cx| {
                choose(Some(Chosen { shape, color }), window, cx);
            })
        });
        let own = {
            let label = i18n::text("picture.own", cx);
            Action::new(
                "picture-own",
                label,
                ActionLook::Quiet,
                move |window, cx| {
                    choose(None, window, cx);
                },
            )
        };
        let done = Action::new(
            "picture-done",
            i18n::text("tick.done", cx),
            ActionLook::Main,
            Window::close_dialog,
        );
        let title = i18n::text("picture.title", cx);
        let shapes = Gallery::new("shapes", title.clone(), shapes);
        let colors = Gallery::new("colors", i18n::text("picture.color", cx), colors);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(
            Contents::new()
                .child(shapes)
                .child(colors)
                .buttons([own, done]),
        )
    });
}

/// A portrait to press.
pub fn button(
    portrait: Portrait,
    cx: &App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = i18n::text("picture.title", cx);
    div()
        .id("picture")
        // How a test finds what to press; nothing outside the tests.
        .debug_selector(|| "picture".to_owned())
        .flex_none()
        .role(Role::Button)
        .aria_label(name.clone())
        .cursor_pointer()
        .hover(|style| style.opacity(0.8))
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .on_click(move |_, window, cx| press(window, cx))
        .child(portrait)
        .into_any_element()
}

fn shape_key(shape: Shape) -> &'static str {
    match shape {
        Shape::Cat => "picture.shape.cat",
        Shape::Sprout => "picture.shape.sprout",
        Shape::Horns => "picture.shape.horns",
        Shape::Crown => "picture.shape.crown",
        Shape::Hare => "picture.shape.hare",
        Shape::Mail => "picture.shape.mail",
        Shape::Cart => "picture.shape.cart",
        Shape::Megaphone => "picture.shape.megaphone",
        Shape::Coin => "picture.shape.coin",
        Shape::Chat => "picture.shape.chat",
        Shape::Star => "picture.shape.star",
        Shape::Heart => "picture.shape.heart",
        Shape::Bolt => "picture.shape.bolt",
        Shape::Game => "picture.shape.game",
        Shape::Music => "picture.shape.music",
        Shape::Camera => "picture.shape.camera",
        Shape::House => "picture.shape.house",
        Shape::Globe => "picture.shape.globe",
    }
}
