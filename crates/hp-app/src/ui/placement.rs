//! Where the window opens: where it was on that monitor, and always within reach (07 §2.1).

use gpui_kit::{App, Bounds, Pixels, Size, WindowBounds, point, px, size};
use hp_domain::settings::{MAX_WINDOW_PLACEMENTS, MIN_WINDOW_SIZE, WindowPlacement};

/// The size of the very first window.
const FIRST_SIZE: Size<Pixels> = size(px(1280.), px(800.));

/// A connected monitor.
#[derive(Debug, Clone, PartialEq)]
struct Screen {
    name: String,
    /// The part not covered by the taskbar.
    area: Bounds<Pixels>,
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
pub fn restore(saved: &[WindowPlacement], cx: &App) -> Option<WindowBounds> {
    place(saved, &screens(cx))
}

fn place(saved: &[WindowPlacement], screens: &[Screen]) -> Option<WindowBounds> {
    let known = saved.iter().find_map(|place| {
        let screen = screens.iter().find(|screen| screen.name == place.display)?;
        Some((place, screen))
    });
    let Some((place, screen)) = known else {
        let screen = screens.first()?;
        let size = fitting(FIRST_SIZE, screen.area.size);
        return Some(WindowBounds::Windowed(Bounds::centered_at(
            screen.area.center(),
            size,
        )));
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
    Some(if place.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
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
    bounds: WindowBounds,
    cx: &App,
) -> Option<Vec<WindowPlacement>> {
    let current = describe(bounds, &screens(cx))?;
    Some(with(saved, current))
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

fn describe(bounds: WindowBounds, screens: &[Screen]) -> Option<WindowPlacement> {
    let (bounds, maximized) = match bounds {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    let screen = screens
        .iter()
        .find(|screen| screen.area.contains(&bounds.center()))
        .or_else(|| screens.first())?;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "places on a desktop are small whole numbers"
    )]
    let whole = |value: Pixels| f32::from(value).round() as i32;
    Some(WindowPlacement {
        display: screen.name.clone(),
        x: whole(bounds.left()),
        y: whole(bounds.top()),
        width: whole(bounds.size.width).unsigned_abs(),
        height: whole(bounds.size.height).unsigned_abs(),
        maximized,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    /// A primary monitor and a second one on its left.
    fn two_screens() -> Vec<Screen> {
        vec![
            Screen {
                name: "main".to_owned(),
                area: area(0., 0., 1920., 1040.),
            },
            Screen {
                name: "left".to_owned(),
                area: area(-1920., 0., 1920., 1080.),
            },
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

    #[test]
    fn the_first_window_is_centred_on_the_primary_monitor() {
        let expected = area(320., 120., 1280., 800.);
        assert_eq!(
            place(&[], &two_screens()),
            Some(WindowBounds::Windowed(expected))
        );
    }

    #[test]
    fn a_window_returns_to_its_monitor_and_stays_maximized() {
        let mut place_on_left = saved("left", -1800, 100, 1000, 700);
        place_on_left.maximized = true;
        assert_eq!(
            place(&[place_on_left], &two_screens()),
            Some(WindowBounds::Maximized(area(-1800., 100., 1000., 700.)))
        );
    }

    #[test]
    fn a_window_of_a_missing_monitor_opens_on_the_primary_one() {
        let expected = area(320., 120., 1280., 800.);
        assert_eq!(
            place(&[saved("gone", 5000, 5000, 1000, 700)], &two_screens()),
            Some(WindowBounds::Windowed(expected))
        );
    }

    #[test]
    fn a_window_outside_its_monitor_is_pulled_back_whole() {
        let far = place(&[saved("main", 1900, 1000, 1280, 800)], &two_screens());
        assert_eq!(
            far,
            Some(WindowBounds::Windowed(area(640., 240., 1280., 800.)))
        );
        let huge = place(&[saved("main", -50, -50, 9000, 9000)], &two_screens());
        assert_eq!(
            huge,
            Some(WindowBounds::Windowed(area(0., 0., 1920., 1040.)))
        );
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

    #[test]
    fn a_place_survives_being_saved_and_restored() {
        let bounds = WindowBounds::Windowed(area(-1500., 60., 1200., 800.));
        let place_now = describe(bounds, &two_screens()).unwrap();
        assert_eq!(place_now.display, "left");
        assert_eq!(place(&[place_now], &two_screens()), Some(bounds));
    }
}
