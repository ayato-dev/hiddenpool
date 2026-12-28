//! Menus: of a button that opens one and of anything under the right mouse button. The rows are
//! as large as buttons, and a list inside a list opens in the same place instead of flying out
//! to the side: nothing has to be caught with the pointer.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::Button;
use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Context, Div, Edges, ElementId, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Pixels,
    Point, RenderOnce, Role, ScrollHandle, SharedString, Size, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, anchored, canvas, deferred, div, point, px,
};

use super::action::ActionLook;
use super::feedback::{Hover, floating, focus_of, focus_ring};
use super::form::{Field, Place, arrow};
use super::{Callback, MENU_LAYER, dot};
use crate::motion::{arrival, shade};
use crate::{Glyph, Icon, Logo, LogoPicture, TextRole, TextStyled as _, metrics, tokens};

const MIN_WIDTH: Pixels = px(260.);
/// A longer name is cut.
const MAX_WIDTH: Pixels = px(420.);
const MAX_HEIGHT: Pixels = px(620.);
/// Six lines: enough to see where one is in a list that scrolls.
const MIN_HEIGHT: Pixels = px(256.);
/// Between a menu and the edge of the window.
const MARGIN: Pixels = px(8.);
/// Between a menu and its button.
const GAP: Pixels = px(6.);
/// From the side of a line to its words.
const LINE_SIDE: Pixels = px(12.);

/// Makes the entries each time the menu is drawn, so they are never out of date.
pub type Entries = Rc<dyn Fn(&App) -> Vec<MenuEntry>>;

#[derive(Clone)]
pub struct MenuEntry {
    label: SharedString,
    sign: Option<Sign>,
    keys: Option<SharedString>,
    chosen: bool,
    danger: bool,
    enabled: bool,
    does: Does,
}

/// What stands before the label.
#[derive(Clone, Copy)]
enum Sign {
    Icon(Icon),
    Color(Hsla),
    Logo(Logo),
}

#[derive(Clone)]
enum Does {
    Run(Callback),
    Open(Entries),
    /// Only keeps its neighbours apart.
    Nothing,
}

impl MenuEntry {
    fn new(label: SharedString, does: Does) -> Self {
        Self {
            label,
            sign: None,
            keys: None,
            chosen: false,
            danger: false,
            enabled: true,
            does,
        }
    }

    pub fn item(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self::new(label.into(), Does::Run(Rc::new(run)))
    }

    /// Some room between the entries of one kind and of another.
    #[must_use]
    pub fn separator() -> Self {
        Self::new(SharedString::default(), Does::Nothing).enabled(false)
    }

    /// Opens another list in place of this one.
    pub fn menu(label: impl Into<SharedString>, entries: Entries) -> Self {
        Self::new(label.into(), Does::Open(entries))
    }

    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.sign = Some(Sign::Icon(icon));
        self
    }

    /// A dot of this colour before the label.
    #[must_use]
    pub fn color(mut self, color: Hsla) -> Self {
        self.sign = Some(Sign::Color(color));
        self
    }

    /// The logo of a program before the label.
    #[must_use]
    pub fn logo(mut self, logo: Option<Logo>) -> Self {
        self.sign = logo.map(Sign::Logo);
        self
    }

    /// The shortcut that does the same.
    #[must_use]
    pub fn keys(mut self, keys: Option<SharedString>) -> Self {
        self.keys = keys;
        self
    }

    #[must_use]
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// Takes something away.
    #[must_use]
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    #[must_use]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// A menu that may be open.
struct Menu {
    /// What it belongs to while it is open. It lies below that, or above where there is no room.
    beside: Option<Bounds<Pixels>>,
    /// The lists the person has gone into, by their places in the lists before them.
    path: Vec<usize>,
    /// The line the pointer or the keyboard is on.
    cursor: Option<usize>,
    focus: FocusHandle,
    /// What had the keyboard before.
    before: Option<FocusHandle>,
    scroll: ScrollHandle,
    _left: Subscription,
}

/// A line of an open menu.
struct Line {
    entry: MenuEntry,
    press: Press,
}

impl Line {
    fn height(&self) -> Pixels {
        if self.is_space() {
            px(10.)
        } else {
            metrics::CONTROL_SMALL
        }
    }

    /// It only keeps its neighbours apart.
    fn is_space(&self) -> bool {
        self.entry.label.is_empty()
    }
}

#[derive(Clone)]
enum Press {
    Back,
    Into(usize),
    Run(Callback),
    Nothing,
}

impl Menu {
    fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<Self> {
        window.use_keyed_state((id.clone(), "menu"), cx, |window, cx| {
            let focus = cx.focus_handle();
            // The keyboard has gone elsewhere, or the person to another program.
            let left = cx.on_blur(&focus, window, |this: &mut Self, _, cx| {
                this.beside = None;
                cx.notify();
            });
            Self {
                beside: None,
                path: Vec::new(),
                cursor: None,
                focus,
                before: None,
                scroll: ScrollHandle::new(),
                _left: left,
            }
        })
    }

    fn open(
        &mut self,
        beside: Bounds<Pixels>,
        entries: &Entries,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.beside = Some(beside);
        self.path.clear();
        self.begin(None);
        let lines = self.lines(entries, cx);
        if let Some(chosen) = lines.iter().position(|line| line.entry.chosen) {
            self.scroll.scroll_to_item(chosen);
        }
        self.before = window.focused(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Shows a list from its first line.
    fn begin(&mut self, cursor: Option<usize>) {
        self.cursor = cursor;
        self.scroll.set_offset(Point::default());
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.beside = None;
        if let Some(before) = self.before.take() {
            window.focus(&before, cx);
        }
        cx.notify();
    }

    /// The lines of the list the person is in.
    fn lines(&self, entries: &Entries, cx: &App) -> Vec<Line> {
        let mut list = entries(cx);
        let mut name = None;
        for &ix in &self.path {
            let Some(MenuEntry {
                label,
                does: Does::Open(entries),
                ..
            }) = list.get(ix)
            else {
                break;
            };
            name = Some(label.clone());
            list = Rc::clone(entries)(cx);
        }
        let back = name.map(|name| Line {
            entry: MenuEntry::new(name, Does::Nothing).icon(Icon::Back),
            press: Press::Back,
        });
        let lines = list.into_iter().enumerate().map(|(ix, entry)| Line {
            press: match &entry.does {
                Does::Run(run) if entry.enabled => Press::Run(Rc::clone(run)),
                Does::Open(_) if entry.enabled => Press::Into(ix),
                _ => Press::Nothing,
            },
            entry,
        });
        back.into_iter().chain(lines).collect()
    }
}

fn press(menu: &Entity<Menu>, what: &Press, window: &mut Window, cx: &mut App) {
    match what {
        Press::Nothing => {}
        Press::Back => menu.update(cx, |menu, cx| {
            menu.path.pop();
            menu.begin(None);
            cx.notify();
        }),
        Press::Into(ix) => menu.update(cx, |menu, cx| {
            menu.path.push(*ix);
            // Whoever came with the keyboard goes on with it.
            menu.begin(window.last_input_was_keyboard().then_some(0));
            cx.notify();
        }),
        Press::Run(run) => {
            menu.update(cx, |menu, cx| menu.close(window, cx));
            run(window, cx);
        }
    }
}

/// Where a key takes the cursor among the lines that can be pressed.
fn step(key: &str, from: Option<usize>, stops: &[usize]) -> Option<usize> {
    let (first, last) = (*stops.first()?, *stops.last()?);
    let from = from.filter(|from| stops.contains(from));
    match (key, from) {
        ("home", _) | ("down", None) => Some(first),
        ("end", _) | ("up", None) => Some(last),
        ("down", Some(from)) => stops.iter().copied().find(|&ix| ix > from).or(Some(first)),
        ("up", Some(from)) => {
            let before = stops.iter().rev().copied().find(|&ix| ix < from);
            before.or(Some(last))
        }
        _ => None,
    }
}

fn on_key(menu: &Entity<Menu>, presses: &[Press], key: &str, window: &mut Window, cx: &mut App) {
    let stops: Vec<usize> = (0..presses.len())
        .filter(|&ix| !matches!(presses[ix], Press::Nothing))
        .collect();
    let (cursor, is_inside) = {
        let menu = menu.read(cx);
        (menu.cursor, !menu.path.is_empty())
    };
    let under = cursor.and_then(|ix| presses.get(ix));
    match (key, under) {
        ("escape", _) => menu.update(cx, |menu, cx| menu.close(window, cx)),
        ("enter" | "space", Some(under)) | ("right", Some(under @ Press::Into(_))) => {
            press(menu, under, window, cx);
        }
        ("left" | "backspace", _) if is_inside => press(menu, &Press::Back, window, cx),
        _ => {
            if let Some(to) = step(key, cursor, &stops) {
                menu.update(cx, |menu, cx| {
                    menu.cursor = Some(to);
                    menu.scroll.scroll_to_item(to);
                    cx.notify();
                });
            }
        }
    }
    // The page under the menu does not hear the keys meant for it.
    cx.stop_propagation();
}

/// Whether a menu as high as `height` opens below the button at `place`, and how high it may be:
/// it scrolls rather than lies over the button.
fn room(place: Bounds<Pixels>, height: Pixels, screen: Pixels) -> (bool, Pixels) {
    let below = screen - MARGIN - place.bottom();
    let above = place.top() - MARGIN;
    let is_below = height <= below || below >= above || (height > above && below >= MIN_HEIGHT);
    let room = if is_below { below } else { above };
    // At the pointer there is no button to keep in sight.
    if place.is_empty() || room < MIN_HEIGHT {
        return (is_below, screen - MARGIN * 2.);
    }
    if height <= room {
        return (is_below, room);
    }
    // Half of a line at the end tells that there are more of them.
    let lines = ((room - metrics::ISLAND_SPACE) / metrics::CONTROL_SMALL - 0.5).floor() + 0.5;
    let cut = metrics::ISLAND_SPACE + metrics::CONTROL_SMALL * lines;
    (is_below, cut)
}

/// The menu itself while it is open. It lies above the page and above every window, also above
/// one that was opened over another.
fn opened(
    id: &ElementId,
    name: Option<SharedString>,
    menu: &Entity<Menu>,
    entries: &Entries,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (place, cursor, focus, scroll, depth) = {
        let menu = menu.read(cx);
        let depth = menu.path.len();
        (
            menu.beside?,
            menu.cursor,
            menu.focus.clone(),
            menu.scroll.clone(),
            depth,
        )
    };
    let lines = menu.read(cx).lines(entries, cx);
    let presses: Vec<Press> = lines.iter().map(|line| line.press.clone()).collect();
    let has_signs = lines.iter().any(|line| line.entry.sign.is_some());
    let height = lines.iter().map(Line::height).sum::<Pixels>();
    let rows: Vec<AnyElement> = lines
        .into_iter()
        .enumerate()
        .map(|(ix, line)| row(ix, line, cursor == Some(ix), has_signs, menu, cx))
        .collect();
    let t = tokens(cx);
    let screen = window.viewport_size();
    let height = (height + metrics::ISLAND_SPACE * 2.).min(MAX_HEIGHT);
    let (is_below, most) = room(place, height, screen.height);
    let (corner, at) = if is_below {
        (Anchor::TopLeft, place.bottom_left())
    } else {
        (Anchor::BottomLeft, place.origin)
    };
    let arrived = arrival((id.clone(), format!("menu-{depth}")), window, cx);
    // In a dialog the kit takes these two keys for its own answers before anybody hears of them.
    let (keys, presses) = (menu.clone(), Rc::<[Press]>::from(presses));
    let answer = |key: &'static str| {
        let (menu, presses) = (menu.clone(), Rc::clone(&presses));
        move |window: &mut Window, cx: &mut App| on_key(&menu, &presses, key, window, cx)
    };
    let (cancel, confirm) = (answer("escape"), answer("enter"));
    let panel = div()
        .id("menu")
        .debug_selector(|| "menu".to_owned())
        .role(Role::Menu)
        .when_some(name, gpui_kit::Stateful::aria_label)
        .track_focus(&focus)
        .on_action(move |_: &Cancel, window, cx| cancel(window, cx))
        .on_action(move |_: &Confirm, window, cx| confirm(window, cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            on_key(&keys, &presses, &event.keystroke.key, window, cx);
        })
        // A press inside is not a press beside it.
        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
        .relative()
        .top(px(6. * (1. - arrived)))
        .opacity(arrived)
        .flex()
        .flex_col()
        .min_w(MIN_WIDTH)
        .max_w(MAX_WIDTH)
        .max_h(most.min(MAX_HEIGHT))
        .p(metrics::ISLAND_SPACE)
        .rounded(metrics::RADIUS_SMALL + metrics::ISLAND_SPACE)
        .bg(t.bg.pop().0)
        .shadow(floating(px(14.), px(44.)))
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .children(rows);
    let beside = menu.clone();
    // Lies over the whole window, so the press that closes the menu does nothing else.
    let ground = div()
        .occlude()
        .w(screen.width)
        .h(screen.height)
        .on_any_mouse_down(move |_, window, cx| {
            beside.update(cx, |menu, cx| menu.close(window, cx));
            cx.stop_propagation();
        })
        .child(
            anchored()
                .anchor(corner)
                .position(at)
                .snap_to_window_with_margin(MARGIN)
                .child(panel),
        );
    let over = anchored().position(point(px(0.), px(0.))).child(ground);
    Some(deferred(over).with_priority(MENU_LAYER).into_any_element())
}

fn row(
    ix: usize,
    line: Line,
    under_cursor: bool,
    has_signs: bool,
    menu: &Entity<Menu>,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let height = line.height();
    if line.is_space() {
        return div().flex_none().h(height).into_any_element();
    }
    let Line { entry, press: what } = line;
    let ink = if entry.danger {
        t.signal.fg
    } else {
        t.text.primary
    };
    let sign = has_signs.then(|| {
        div()
            .flex()
            .flex_none()
            .w(metrics::ICON)
            .justify_center()
            .text_color(if entry.danger { ink } else { t.text.tertiary })
            .children(entry.sign.map(|sign| match sign {
                Sign::Icon(icon) => Glyph::new(icon, metrics::ICON).into_any_element(),
                Sign::Color(color) => dot(color).into_any_element(),
                Sign::Logo(logo) => LogoPicture::new(logo, metrics::ICON).into_any_element(),
            }))
    });
    let mark = match (&what, entry.chosen) {
        (Press::Into(_), _) => Some(Icon::Next),
        (_, true) => Some(Icon::Check),
        _ => None,
    };
    let can_press = !matches!(what, Press::Nothing);
    let role = if matches!(what, Press::Back) {
        TextRole::BodyStrong
    } else {
        TextRole::Body
    };
    let (hovered, pressed) = (menu.clone(), menu.clone());
    div()
        .id(ix)
        // How a test finds what to press; nothing outside the tests.
        .debug_selector(move || format!("menu-{ix}"))
        .role(Role::MenuItem)
        .aria_label(entry.label.clone())
        .aria_selected(entry.chosen)
        .flex()
        .flex_none()
        .h(height)
        .items_center()
        .gap(px(12.))
        .px(LINE_SIDE)
        .rounded(metrics::RADIUS_SMALL)
        .text_role(role)
        .text_color(ink)
        .when(under_cursor, |this| {
            this.bg(t.bg.pop().1).aria_active_descendant()
        })
        .when(!can_press, |this| this.opacity(0.45))
        .when(can_press, |this| {
            this.on_hover(move |&over, window, cx| {
                hovered.update(cx, |menu, cx| {
                    if over {
                        menu.cursor = Some(ix);
                    } else if menu.cursor == Some(ix) && !window.last_input_was_keyboard() {
                        menu.cursor = None;
                    }
                    cx.notify();
                });
            })
            .on_click(move |_, window, cx| press(&pressed, &what, window, cx))
        })
        .children(sign)
        .child(div().flex_1().min_w_0().truncate().child(entry.label))
        .children(entry.keys.map(|keys| {
            div()
                .pl(px(24.))
                .text_role(TextRole::Caption)
                .text_color(t.text.tertiary)
                .child(keys)
        }))
        .children(mark.map(|icon| {
            div()
                .pl(px(12.))
                .text_color(t.text.tertiary)
                .child(Glyph::new(icon, metrics::ICON_SMALL))
        }))
        .into_any_element()
}

/// Remembers where an element lies in the window.
fn place(bounds: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement + use<> {
    let bounds = Rc::clone(bounds);
    canvas(move |now, _, _| bounds.set(now), |_, (), _, _| {})
        .absolute()
        .size_full()
}

/// Opens `entries` under the right mouse button.
pub fn context_menu(
    id: impl Into<ElementId>,
    element: impl IntoElement,
    entries: Entries,
) -> ContextMenu {
    ContextMenu {
        id: id.into(),
        element: element.into_any_element(),
        entries,
    }
}

#[derive(IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    element: AnyElement,
    entries: Entries,
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let menu = Menu::of(&self.id, window, cx);
        let entries = self.entries;
        let shown = opened(&self.id, None, &menu, &entries, window, cx);
        div()
            .id(self.id)
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                let pointer = Bounds::new(event.position, Size::default());
                menu.update(cx, |menu, cx| menu.open(pointer, &entries, window, cx));
                cx.stop_propagation();
            })
            .child(self.element)
            .children(shown)
    }
}

/// A button that opens a menu below itself. It is as wide as what it stands in, unless it is
/// told otherwise.
#[derive(IntoElement)]
pub struct MenuButton {
    id: ElementId,
    name: SharedString,
    content: AnyElement,
    arrow: bool,
    raised: bool,
    width: Option<Pixels>,
    height: Pixels,
    place: Place,
    entries: Entries,
}

impl MenuButton {
    /// `content` is what the button shows, and `name` how a screen reader says it. In a form the
    /// name of the line comes before it.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        content: impl IntoElement,
        entries: Entries,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            content: content.into_any_element(),
            arrow: true,
            raised: false,
            width: None,
            height: metrics::CONTROL,
            place: Place::default(),
            entries,
        }
    }

    #[must_use]
    pub fn size(mut self, width: Pixels, height: Pixels) -> Self {
        self.width = Some(width);
        self.height = height;
        self
    }

    /// On the ground between the islands.
    #[must_use]
    pub fn raised(mut self) -> Self {
        self.raised = true;
        self
    }

    /// An icon that everybody knows as a menu needs no arrow, and its words are in the tooltip.
    #[must_use]
    pub fn icon(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        icon: Icon,
        entries: Entries,
    ) -> Self {
        Self {
            arrow: false,
            width: Some(metrics::CONTROL),
            ..Self::new(id, name, Glyph::new(icon, metrics::ICON), entries)
        }
    }
}

impl Field for MenuButton {
    fn placed(mut self, place: Place) -> AnyElement {
        self.place = place;
        self.into_any_element()
    }
}

impl RenderOnce for MenuButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let mut in_line = self.place;
        let menu = Menu::of(&self.id, window, cx);
        let name = in_line.called_with(&self.name);
        let shown = opened(
            &self.id,
            Some(name.clone()),
            &menu,
            &self.entries,
            window,
            cx,
        );
        let hover = Hover::of(&self.id, window, cx);
        let focus = focus_of(&self.id, window, cx);
        let ring = focus_ring(&focus, metrics::RADIUS, window, cx);
        let ring = ring.map(|ring| in_line.edge.round(ring));
        let look = if self.raised {
            ActionLook::Raised
        } else {
            ActionLook::Quiet
        };
        let grounds = look.grounds(t);
        // While its menu is open, the button is held.
        let is_open = shown.is_some();
        let ground = if is_open {
            grounds[2]
        } else {
            hover.choose(grounds, cx)
        };
        let ground = shade(&self.id, "ground", ground, window, cx);
        let bounds = window.use_keyed_state((self.id.clone(), "bounds"), cx, |_, _| Rc::default());
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::clone(bounds.read(cx));
        let place = place(&bounds);
        let selector = self.id.to_string();
        let (hint, has_words) = (self.name, self.arrow);
        let entries = self.entries;
        // The words of the menu stand below the words of the value.
        let words = in_line.indent() - metrics::ISLAND_SPACE - LINE_SIDE;
        let left = if in_line.has_name() { words } else { px(0.) };
        let end = in_line.end(metrics::FIELD_SPACE);
        let button = in_line
            .edge
            .round(Button::new(self.id))
            .accessibility_label(name)
            .track_focus(&focus)
            .on_click(move |_, window, cx| {
                let mut beside = bounds.get().extend(Edges {
                    top: GAP,
                    bottom: GAP,
                    ..Edges::default()
                });
                beside.origin.x += left;
                menu.update(cx, |menu, cx| menu.open(beside, &entries, window, cx));
            })
            .relative()
            .flex()
            .size_full()
            .items_center()
            .bg(ground)
            .text_color(t.text.primary)
            .map(|this| {
                if has_words {
                    this.px(metrics::FIELD_SPACE)
                } else {
                    // Under an open menu the hint would lie over its lines.
                    this.justify_center().when(!is_open, |this| {
                        this.tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                    })
                }
            })
            .children(in_line.name(cx))
            .child(content(self.content, selector))
            .when(has_words, |this| this.child(arrow(cx).ml_auto()))
            .children(end)
            .children(ring);
        div()
            .relative()
            .flex_none()
            .map(|this| match self.width {
                Some(width) => this.w(width),
                None => this.w_full(),
            })
            .h(self.height)
            .child(place)
            .child(hover.track(button))
            .children(shown)
    }
}

fn content(content: AnyElement, selector: String) -> Div {
    div()
        // How a test finds what to press; nothing outside the tests.
        .debug_selector(move || selector)
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(10.))
        .child(content)
}

#[cfg(test)]
mod tests {
    use gpui_kit::size;

    use super::*;

    #[test]
    fn a_menu_scrolls_rather_than_hides_its_button() {
        let button = |top: f32| Bounds::new(point(px(0.), px(top)), size(px(200.), px(48.)));
        let screen = px(800.);
        // Where it fits, below at first.
        assert!(room(button(100.), px(600.), screen).0);
        assert!(!room(button(700.), px(600.), screen).0);
        // Where it fits nowhere it still falls down and ends in the middle of a line, unless
        // there is next to nothing.
        assert_eq!(room(button(300.), px(600.), screen), (true, px(428.)));
        assert_eq!(room(button(450.), px(600.), screen), (true, px(268.)));
        assert_eq!(room(button(500.), px(600.), screen), (false, px(468.)));
        // A low window has no room on either side, and the pointer is no button.
        assert_eq!(room(button(100.), px(600.), px(240.)).1, px(224.));
        let pointer = Bounds::new(point(px(0.), px(400.)), size(px(0.), px(0.)));
        assert_eq!(room(pointer, px(600.), screen), (true, px(784.)));
    }

    #[test]
    fn arrows_go_round_and_pass_by_what_cannot_be_pressed() {
        let stops = [0, 1, 3, 6];
        assert_eq!(step("down", None, &stops), Some(0));
        assert_eq!(step("up", None, &stops), Some(6));
        assert_eq!(step("down", Some(1), &stops), Some(3));
        assert_eq!(step("up", Some(3), &stops), Some(1));
        assert_eq!(step("down", Some(6), &stops), Some(0));
        assert_eq!(step("up", Some(0), &stops), Some(6));
        assert_eq!(step("end", Some(0), &stops), Some(6));
        assert_eq!(step("a", Some(0), &stops), None);
        assert_eq!(step("down", None, &[]), None);
    }
}
