//! Where the window opens: where it was on that monitor, and always within reach (07 §2.1).

use gpui_kit::{App, Bounds, DisplayId, Pixels, Size, Window, WindowBounds, point, px, size};
use hp_domain::settings::{MAX_WINDOW_PLACEMENTS, MIN_WINDOW_SIZE, WindowPlacement};

/// The size of the very first window.
const FIRST_SIZE: Size<Pixels> = size(px(1280.), px(800.));

/// A connected monitor.
#[derive(Debug, Clone, PartialEq)]
struct Screen {
    id: DisplayId,
    name: String,
    /// The part not covered by the taskbar.
    area: Bounds<Pixels>,
}

/// Where a window stands. A Mac counts from the corner of every monitor, and Windows in points of
/// its own size, so a place means nothing without its monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub display: DisplayId,
    pub bounds: WindowBounds,
}

pub fn min_size() -> Size<Pixels> {
    #[allow(clippy::cast_precision_loss, reason = "window sizes are exact in f32")]
    let (width, height) = (MIN_WINDOW_SIZE.0 as f32, MIN_WINDOW_SIZE.1 as f32);
    size(px(width), px(height))
}

fn screens(cx: &App) -> Vec<Screen> {
    let primary = cx.primary_display().map(|display| display.id());
    let mut displays = cx.displays();
    // The primary monitor first: it takes the window whose own monitor is gone.
    displays.sort_by_key(|display| Some(display.id()) != primary);
    displays
        .iter()
        .map(|display| Screen {
            id: display.id(),
            // Without a stable id the place of the monitor on the desktop names it.
            name: display.uuid().map_or_else(
                |_| format!("{:?}", display.bounds().origin),
                |id| id.to_string(),
            ),
            area: display.visible_bounds(),
        })
        .collect()
}

/// Where to open the window, given the places it had before.
pub fn restore(saved: &[WindowPlacement], cx: &App) -> Option<Spot> {
    place(saved, &screens(cx))
}

fn place(saved: &[WindowPlacement], screens: &[Screen]) -> Option<Spot> {
    let known = saved.iter().find_map(|place| {
        let screen = screens.iter().find(|screen| screen.name == place.display)?;
        Some((place, screen))
    });
    let Some((place, screen)) = known else {
        let screen = screens.first()?;
        let size = fitting(FIRST_SIZE, screen.area.size);
        let bounds = Bounds::centered_at(screen.area.center(), size);
        return Some(Spot {
            display: screen.id,
            bounds: WindowBounds::Windowed(bounds),
        });
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "places on a desktop are exact in f32"
    )]
    let wanted = Bounds::new(
        point(px(place.x as f32), px(place.y as f32)),
        size(px(place.width as f32), px(place.height as f32)),
    );
    let bounds = pulled_into(screen.area, wanted);
    Some(Spot {
        display: screen.id,
        bounds: if place.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        },
    })
}

/// `wanted`, but not larger than `room` where the window can still be that small.
fn fitting(wanted: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    wanted.min(&room).max(&min_size())
}

/// Moves a window so that it lies on its monitor; its top left corner wins if it is too large.
fn pulled_into(area: Bounds<Pixels>, wanted: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = fitting(wanted.size, area.size);
    let furthest = area.bottom_right() - point(size.width, size.height);
    let origin = point(
        wanted.origin.x.min(furthest.x).max(area.left()),
        wanted.origin.y.min(furthest.y).max(area.top()),
    );
    Bounds::new(origin, size)
}

/// `saved` with the place the window has now, the latest first and one for each monitor.
pub fn remember(
    saved: &[WindowPlacement],
    window: &Window,
    cx: &App,
) -> Option<Vec<WindowPlacement>> {
    let own = window.display(cx)?.id();
    let screen = screens(cx).into_iter().find(|screen| screen.id == own)?;
    Some(with(saved, describe(window.window_bounds(), &screen)))
}

fn with(saved: &[WindowPlacement], current: WindowPlacement) -> Vec<WindowPlacement> {
    let others = saved
        .iter()
        .filter(|place| place.display != current.display)
        .cloned()
        .collect::<Vec<_>>();
    std::iter::once(current)
        .chain(others)
        .take(MAX_WINDOW_PLACEMENTS)
        .collect()
}

fn describe(bounds: WindowBounds, screen: &Screen) -> WindowPlacement {
    let (bounds, maximized) = match bounds {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "places on a desktop are small whole numbers"
    )]
    let whole = |value: Pixels| f32::from(value).round() as i32;
    WindowPlacement {
        display: screen.name.clone(),
        x: whole(bounds.left()),
        y: whole(bounds.top()),
        width: whole(bounds.size.width).unsigned_abs(),
        height: whole(bounds.size.height).unsigned_abs(),
        maximized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    fn screen(id: u64, name: &str, area: Bounds<Pixels>) -> Screen {
        Screen {
            id: DisplayId::new(id),
            name: name.to_owned(),
            area,
        }
    }

    /// A primary monitor and a second one on its left, as Windows counts.
    fn two_screens() -> Vec<Screen> {
        vec![
            screen(1, "main", area(0., 0., 1920., 1040.)),
            screen(2, "left", area(-1920., 0., 1920., 1080.)),
        ]
    }

    fn saved(display: &str, x: i32, y: i32, width: u32, height: u32) -> WindowPlacement {
        WindowPlacement {
            display: display.to_owned(),
            x,
            y,
            width,
            height,
            maximized: false,
        }
    }

    fn spot(display: u64, bounds: Bounds<Pixels>) -> Spot {
        Spot {
            display: DisplayId::new(display),
            bounds: WindowBounds::Windowed(bounds),
        }
    }

    #[test]
    fn the_first_window_is_centred_on_the_primary_monitor() {
        let expected = Some(spot(1, area(320., 120., 1280., 800.)));
        assert_eq!(place(&[], &two_screens()), expected);
    }

    #[test]
    fn a_window_returns_to_its_monitor_and_stays_maximized() {
        let mut place_on_left = saved("left", -1800, 100, 1000, 700);
        place_on_left.maximized = true;
        assert_eq!(
            place(&[place_on_left], &two_screens()),
            Some(Spot {
                display: DisplayId::new(2),
                bounds: WindowBounds::Maximized(area(-1800., 100., 1000., 700.)),
            })
        );
    }

    /// On a Mac both monitors begin at zero, and the same numbers are a place on either.
    #[test]
    fn a_place_belongs_to_its_monitor_even_where_all_of_them_begin_at_zero() {
        let screens = [
            screen(1, "main", area(0., 25., 1470., 931.)),
            screen(2, "large", area(0., 0., 2560., 1440.)),
        ];
        let bounds = area(100., 60., 1200., 800.);
        for screen in &screens {
            let now = describe(WindowBounds::Windowed(bounds), screen);
            assert_eq!(now.display, screen.name);
            let back = place(&[now], &screens).unwrap();
            assert_eq!(back.display, screen.id);
            assert_eq!(back.bounds, WindowBounds::Windowed(bounds));
        }
    }

    #[test]
    fn a_window_of_a_missing_monitor_opens_on_the_primary_one() {
        let expected = Some(spot(1, area(320., 120., 1280., 800.)));
        assert_eq!(
            place(&[saved("gone", 5000, 5000, 1000, 700)], &two_screens()),
            expected
        );
    }

    #[test]
    fn a_window_outside_its_monitor_is_pulled_back_whole() {
        let far = place(&[saved("main", 1900, 1000, 1280, 800)], &two_screens());
        assert_eq!(far, Some(spot(1, area(640., 240., 1280., 800.))));
        let huge = place(&[saved("main", -50, -50, 9000, 9000)], &two_screens());
        assert_eq!(huge, Some(spot(1, area(0., 0., 1920., 1040.))));
    }

    #[test]
    fn each_monitor_keeps_its_last_place_and_the_latest_comes_first() {
        let before = vec![
            saved("main", 0, 0, 1000, 700),
            saved("left", 0, 0, 1100, 700),
        ];
        let after = with(&before, saved("left", 10, 10, 1200, 700));
        assert_eq!(
            after,
            vec![
                saved("left", 10, 10, 1200, 700),
                saved("main", 0, 0, 1000, 700)
            ]
        );
        let many = (0..20).fold(Vec::new(), |places, ix| {
            with(&places, saved(&format!("screen-{ix}"), 0, 0, 1000, 700))
        });
        assert_eq!(many.len(), MAX_WINDOW_PLACEMENTS);
        assert_eq!(many[0].display, "screen-19");
    }
}
