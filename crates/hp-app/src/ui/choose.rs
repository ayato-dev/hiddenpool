//! One of many: a list with a search, for what does not fit into a menu.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Div, Entity, Hsla, IntoElement as _, ParentElement as _,
    Pixels, SharedString, Styled as _, Window, div, px,
};
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::{Callback, dot};
use hp_ui::{
    Glyph, Icon, Picture, Portrait, TextRole, TextStyled as _, ThemeMode, metrics, theme, tokens,
};

use super::i18n;

/// Something to choose.
#[derive(Debug, Clone)]
pub struct Offer {
    /// What the core calls it. It is found by this as well.
    pub value: String,
    pub label: SharedString,
    pub sign: Option<Sign>,
    /// A word at the end of the row that tells offers of several kinds apart.
    pub note: Option<SharedString>,
}

/// Offers that stand together.
#[derive(Debug, Clone)]
pub struct Section {
    /// `None`: there is only one kind of them.
    pub title: Option<SharedString>,
    pub offers: Vec<Offer>,
}

/// A button under a list. It closes the list first.
#[derive(Clone)]
pub struct Foot {
    pub label: SharedString,
    pub icon: Icon,
    pub run: Callback,
}

impl Foot {
    fn button((ix, foot): (usize, Self)) -> Action {
        let Self { label, icon, run } = foot;
        let press = move |window: &mut Window, cx: &mut App| {
            window.close_dialog(cx);
            let run = Rc::clone(&run);
            // One window cannot open while the other is still there.
            window.defer(cx, move |window, cx| run(window, cx));
        };
        Action::new(("choose-foot", ix), label, ActionLook::Quiet, press).icon(icon)
    }
}

/// What stands before an offer.
#[derive(Debug, Clone, Copy)]
pub enum Sign {
    Icon(Icon),
    /// The colour of a group.
    Color(Hsla),
    /// The picture of a profile.
    Portrait(Picture),
}

impl Sign {
    fn show(self, cx: &App) -> AnyElement {
        match self {
            Self::Icon(icon) => div()
                .text_color(tokens(cx).text.tertiary)
                .child(Glyph::new(icon, metrics::ICON))
                .into_any_element(),
            Self::Color(color) => dot(color).into_any_element(),
            Self::Portrait(picture) => {
                Portrait::new(picture, metrics::PICTURE_SMALL).into_any_element()
            }
        }
    }
}

/// What gpui-kit leaves between the rows of a list and its edges.
const KIT_SPACE: Pixels = px(4.);

/// A list with a search over the whole width of a window.
///
/// Gives the kit its rows once and again only when they have changed. Handed rows, the kit forgets
/// how high they were and takes those out of sight for lower than they are, so a list that got
/// them on every frame would run away from the fingers and jump back near its end.
pub struct SearchList<T> {
    state: Entity<CommandState>,
    /// What the rows were made of, with the theme and the height they were given in.
    made_of: RefCell<Option<(ThemeMode, Pixels, T)>>,
}

impl<T: PartialEq> SearchList<T> {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            state: cx.new(|cx| CommandState::new(window, cx)),
            made_of: RefCell::default(),
        }
    }

    /// What is written in the search.
    pub fn query(&self, cx: &App) -> SharedString {
        self.state.read(cx).query(cx)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |state, cx| state.focus(window, cx));
    }

    /// The list for this frame. `fill` puts the words and the rows into it and is asked again
    /// only when `made_of` is not what it was.
    pub fn show(
        &self,
        made_of: T,
        window: &Window,
        cx: &App,
        fill: impl FnOnce(Command, &App) -> Command,
    ) -> AnyElement {
        let height = px(480.).min(dialog::room(window));
        let made_of = Some((theme::mode(cx), height, made_of));
        if *self.made_of.borrow() == made_of {
            return self.state.clone().into_any_element();
        }
        self.made_of.replace(made_of);
        let list = Command::new(&self.state)
            .large()
            .bordered(false)
            .bg(tokens(cx).bg.island)
            .max_h(height)
            // Every other list of the program stops at its ends. On a Mac the kit would pull this
            // one past them, and throw it further still when the fingers have already left.
            .scroll_bounce(false)
            // The rows end where the window ends for everything else in it.
            .w_auto()
            .mx(-KIT_SPACE)
            .mb(-KIT_SPACE)
            .rounded(metrics::RADIUS + KIT_SPACE);
        fill(list, cx).into_any_element()
    }
}

/// A row of such a list: a picture, words and, at the end, a few more or a mark.
pub fn row(sign: Option<AnyElement>, name: SharedString, note: Option<AnyElement>) -> Div {
    let sign = sign.map(|sign| {
        div()
            .flex()
            .flex_none()
            .w(metrics::TILE_SMALL)
            .justify_center()
            .child(sign)
    });
    let note = note.map(|note| {
        div()
            .flex_none()
            .pr(px(6.))
            .text_role(TextRole::Caption)
            .child(note)
    });
    div()
        .flex()
        .w_full()
        .h(metrics::CONTROL_SMALL)
        .items_center()
        .gap(px(12.))
        .children(sign)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_role(TextRole::Body)
                .child(name),
        )
        .children(note)
}

/// Marks what is chosen now.
pub fn mark() -> AnyElement {
    Glyph::new(Icon::Check, metrics::ICON_SMALL).into_any_element()
}

/// Shows the offers in their order.
pub fn open(
    placeholder: SharedString,
    offers: Vec<Offer>,
    on_choose: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let title = None;
    let all = vec![Section { title, offers }];
    open_sections(placeholder, all, Vec::new(), None, on_choose, window, cx);
}

/// The same with a heading over each section and buttons under all of them; `current` is marked.
pub fn open_sections(
    placeholder: SharedString,
    sections: Vec<Section>,
    feet: Vec<Foot>,
    current: Option<&str>,
    on_choose: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let current = current.map(str::to_owned);
    let (sections, on_choose) = (Rc::new(sections), Rc::new(on_choose));
    let list = Rc::new(SearchList::new(window, cx));
    let search = Rc::clone(&list);
    let fill = move |list: Command, cx: &App| {
        let nothing = i18n::text("proxies.pick.nothing", cx);
        let (chosen_from, on_choose) = (Rc::clone(&sections), Rc::clone(&on_choose));
        let list = list
            .aria_label(placeholder.clone())
            .placeholder(placeholder.clone())
            .empty(move |_, _, _| nothing.clone())
            .on_confirm(move |chosen, window, cx| {
                window.close_dialog(cx);
                let section = chosen_from.get(chosen.section);
                let offer = section.and_then(|section| section.offers.get(chosen.row));
                if let Some(offer) = offer {
                    on_choose(offer.value.clone(), window, cx);
                }
            });
        sections.iter().fold(list, |list, section| {
            let offers = section.offers.iter();
            let items = offers.map(|offer| item(offer, current.as_ref() == Some(&offer.value)));
            let group = CommandGroup::new().items(items);
            list.group(match &section.title {
                Some(title) => group.label(title.clone()),
                None => group,
            })
        })
    };
    window.open_dialog(cx, move |dialog, window, cx| {
        let list = list.show((), window, cx, &fill);
        let feet = feet.iter().cloned().enumerate().map(Foot::button);
        dialog::framed(dialog, metrics::WINDOW, cx).child(Contents::new().child(list).buttons(feet))
    });
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    search.focus(window, cx);
}

fn item(offer: &Offer, is_current: bool) -> CommandItem {
    let Offer {
        value,
        label,
        sign,
        note,
    } = offer.clone();
    CommandItem::new()
        .keywords([value])
        .label(label.clone())
        .child(move |_, cx| {
            let sign = sign.map(|sign| sign.show(cx));
            let note = note.clone().map(|note| {
                let quiet = div().text_color(tokens(cx).text.tertiary);
                quiet.child(note).into_any_element()
            });
            // What tells it from the others gives way to the mark.
            let end = if is_current { Some(mark()) } else { note };
            row(sign, label.clone(), end)
        })
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test helpers outside #[test] functions")]

    use std::cell::Cell;
    use std::time::Duration;

    use gpui_kit::{
        Context, IntoElement, Render, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
        VisualTestContext, canvas, point,
    };

    use super::*;

    /// What is on screen: the number of each line and how far down it is.
    type Seen = Rc<RefCell<Vec<(u16, f32)>>>;

    struct Lines {
        list: SearchList<u16>,
        count: u16,
        seen: Seen,
        /// How many times the lines were asked for.
        asked: Rc<Cell<usize>>,
    }

    impl Render for Lines {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.seen.borrow_mut().clear();
            let lines = (0..self.count).map(|ix| {
                let seen = Rc::clone(&self.seen);
                CommandItem::new().child(move |_, _| {
                    let seen = Rc::clone(&seen);
                    let see = move |bounds: gpui_kit::Bounds<_>, _: &mut _, _: &mut _| {
                        seen.borrow_mut().push((ix, bounds.top() / px(1.)));
                    };
                    div().h(px(44.)).child(canvas(see, |_, (), _, _| {}))
                })
            });
            div()
                .size_full()
                .child(self.list.show(self.count, window, cx, |list, _| {
                    self.asked.set(self.asked.get() + 1);
                    list.group(CommandGroup::new().items(lines))
                }))
        }
    }

    struct Screen<'a> {
        cx: &'a mut VisualTestContext,
        seen: Seen,
        asked: Rc<Cell<usize>>,
    }

    impl<'a> Screen<'a> {
        fn with(count: u16, cx: &'a mut TestAppContext) -> Self {
            cx.update(|cx| hp_ui::init(ThemeMode::Light, cx).unwrap());
            let (seen, asked) = (Seen::default(), Rc::<Cell<usize>>::default());
            let (lines, counter) = (Rc::clone(&seen), Rc::clone(&asked));
            let (_, cx) = cx.add_window_view(|window, cx| Lines {
                list: SearchList::new(window, cx),
                count,
                seen: lines,
                asked: counter,
            });
            let mut screen = Self { cx, seen, asked };
            // The kit knows how high the lines are only after it has drawn them.
            (0..3).for_each(|_| screen.frame());
            screen
        }

        fn frame(&mut self) {
            let executor = self.cx.executor();
            executor.advance_clock(Duration::from_micros(8_333));
            self.cx.update(Window::simulate_next_frame);
            self.cx.run_until_parked();
        }

        /// How far the first line is from the top of the window, be it in sight or not.
        fn top(&self) -> f32 {
            const LINE: f32 = 56.;
            let seen = self.seen.borrow();
            let tops: Vec<f32> = seen
                .iter()
                .map(|(ix, top)| top - f32::from(*ix) * LINE)
                .collect();
            let even = tops.iter().all(|top| (top - tops[0]).abs() < 1.);
            assert!(even, "the lines have come apart: {seen:?}");
            tops[0]
        }

        /// What a trackpad of a Mac sends for one swipe: the fingers come, go faster and faster
        /// and leave, and the momentum dies away by itself. The list goes with it, never further
        /// than it is told, never back, and rests when it is over.
        fn swipe(&mut self, way: f32) {
            let moves = (1_u8..=14).map(|n| (f32::from(n) * 1.6, TouchPhase::Moved));
            let momentum = std::iter::successors(Some(21.5_f32), |last| Some(last * 0.96));
            let momentum = momentum.take_while(|step| *step > 0.3);
            let packets = std::iter::once((0., TouchPhase::Started))
                .chain(moves)
                .chain([(0., TouchPhase::Ended)])
                .chain(momentum.map(|step| (step, TouchPhase::Moved)));
            for (step, touch_phase) in packets {
                let before = self.top();
                self.cx.simulate_event(ScrollEvent {
                    position: point(px(100.), px(200.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(way * step))),
                    touch_phase,
                    ..ScrollEvent::default()
                });
                self.frame();
                let moved = (self.top() - before) * way;
                assert!(
                    (-1. ..=step + 1.).contains(&moved),
                    "{moved} instead of {step}"
                );
            }
            let end = self.top();
            for _ in 0..60 {
                self.frame();
                assert!((self.top() - end).abs() < 1., "it goes on by itself");
            }
        }
    }

    #[gpui_kit::test]
    fn the_list_goes_where_the_fingers_go_and_stops_at_its_ends(cx: &mut TestAppContext) {
        // It fits, it is a little too long, and it is long.
        for (count, fits) in [(3, true), (9, false), (12, false), (300, false)] {
            let mut screen = Screen::with(count, cx);
            let first = screen.top();
            screen.swipe(-1.);
            screen.swipe(-1.);
            assert_eq!((screen.top() - first).abs() < 1., fits, "{count} lines");
            screen.swipe(1.);
            screen.swipe(1.);
            assert!((screen.top() - first).abs() < 1., "{count} lines");
        }
    }

    #[gpui_kit::test]
    fn nobody_makes_the_lines_again_while_they_are_scrolled(cx: &mut TestAppContext) {
        let mut screen = Screen::with(300, cx);
        screen.swipe(-1.);
        assert_eq!(screen.asked.get(), 1);
    }
}
