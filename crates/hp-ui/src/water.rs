//! The water of the pool (07 §16.11): the one bold thing in the interface.
//!
//! A wave is a function of the place in the window, not in the element. Water drawn by the
//! side menu and by the page therefore meets without a seam and looks like one pool.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, App, Bounds, ContentMask, ElementId, Hsla, IntoElement,
    ParentElement as _, PathBuilder, Pixels, Point, RenderOnce, Styled as _, Window, canvas, div,
    fill, point, px, size,
};

use crate::theme::{self, ThemeMode};
use crate::{Tokens, tokens};

/// How long the water swings after the window opens or the theme changes.
const SWING: Duration = Duration::from_millis(1500);
/// How many times it swings before it rests.
const SWINGS: f32 = 2.;
/// How finely a wave is drawn.
const STEP: f32 = 8.;

/// The highest point of a wave above its middle, and with it the space a surface needs.
const CREST: f32 = 5.;

#[derive(Debug, Clone, Copy)]
struct Wave {
    /// From crest to crest.
    length: f32,
    height: f32,
    /// Moves the wave along by a part of its length.
    shift: f32,
    /// Lowers the middle of the wave.
    depth: f32,
}

const FAR: Wave = Wave {
    length: 520.,
    height: CREST,
    shift: 0.3,
    depth: 0.,
};
const NEAR: Wave = Wave {
    length: 480.,
    height: CREST,
    shift: 0.,
    depth: 9.,
};

impl Wave {
    /// The same wave pushed aside by `swing`.
    fn pushed(self, swing: f32) -> Self {
        Self {
            shift: self.shift + swing,
            ..self
        }
    }

    /// How far below the top of the water the surface is at `x`.
    fn at(self, x: f32) -> f32 {
        CREST + self.depth + self.height * (TAU * (x / self.length + self.shift)).sin()
    }

    fn paint(self, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let (left, top) = (f32::from(bounds.left()), f32::from(bounds.top()));
        let right = f32::from(bounds.right());
        let mut path = PathBuilder::fill();
        path.move_to(bounds.bottom_left());
        let mut x = left;
        while x < right {
            path.line_to(point(px(x), px(top + self.at(x))));
            x += STEP;
        }
        path.line_to(point(px(right), px(top + self.at(right))));
        path.line_to(bounds.bottom_right());
        path.close();
        // An empty area gives no path, and then there is nothing to draw.
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

/// Where the water is on its way to rest: 0 at both ends, dying out in between.
fn swing(progress: f32) -> f32 {
    let left = 1. - progress;
    0.12 * left * left * (TAU * SWINGS * progress).sin()
}

/// Water that fills its parent. It swings once when it appears or the theme changes and then
/// stands still, so an idle window draws nothing.
#[derive(Debug, IntoElement)]
pub struct Water {
    id: ElementId,
    rope: bool,
}

impl Water {
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            rope: false,
        }
    }

    /// A lane rope floats on the surface.
    #[must_use]
    pub fn rope(mut self) -> Self {
        self.rope = true;
        self
    }
}

impl RenderOnce for Water {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let rope = self.rope;
        let theme = match theme::mode(cx) {
            ThemeMode::Day => "day",
            ThemeMode::Night => "night",
        };
        div().absolute().inset_0().with_animation(
            (self.id, theme),
            Animation::new(SWING),
            move |this, progress| {
                let swing = swing(progress);
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            FAR.pushed(-swing).paint(bounds, t.water.back, window);
                            let near = NEAR.pushed(swing);
                            near.paint(bounds, t.water.front, window);
                            if rope {
                                paint_floating_rope(bounds, near, t, window);
                            }
                        },
                    )
                    .size_full(),
                )
            },
        )
    }
}

/// Floats of a lane rope that ride `wave`, four white and four red in turn.
fn paint_floating_rope(bounds: Bounds<Pixels>, wave: Wave, t: &Tokens, window: &mut Window) {
    const GAP: f32 = 17.;
    let float = size(px(14.), px(11.));
    let mut ix = 0u16;
    loop {
        let x = f32::from(bounds.left()) + 8. + f32::from(ix) * GAP;
        if x > f32::from(bounds.right()) {
            return;
        }
        let middle = point(px(x), bounds.top() + px(wave.at(x)));
        let color = if (ix / 4).is_multiple_of(2) {
            t.bg.raised
        } else {
            t.signal.fg
        };
        window.paint_quad(fill(Bounds::centered_at(middle, float), color).corner_radii(px(4.5)));
        ix += 1;
    }
}

/// The picture of a theme: the pool at that time of day. With two themes the picture is split
/// between them.
#[derive(Debug, IntoElement)]
pub struct PoolPicture {
    left: ThemeMode,
    right: ThemeMode,
}

impl PoolPicture {
    #[must_use]
    pub fn new(mode: ThemeMode) -> Self {
        Self {
            left: mode,
            right: mode,
        }
    }

    #[must_use]
    pub fn split(left: ThemeMode, right: ThemeMode) -> Self {
        Self { left, right }
    }
}

impl RenderOnce for PoolPicture {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_pool(bounds, self.left, window);
                if self.right != self.left {
                    let half = Bounds::from_corners(
                        point(bounds.center().x, bounds.top()),
                        bounds.bottom_right(),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: half }), |window| {
                        paint_pool(bounds, self.right, window);
                    });
                }
            },
        )
        .size_full()
    }
}

fn paint_pool(bounds: Bounds<Pixels>, mode: ThemeMode, window: &mut Window) {
    let t = mode.tokens();
    window.paint_quad(fill(bounds, t.bg.page));
    let sky = point(bounds.right() - px(34.), bounds.top() + px(26.));
    paint_disc(sky, px(11.), t.sky_light, window);
    if mode == ThemeMode::Night {
        // The shadow on the moon.
        paint_disc(sky + point(px(5.), px(-4.)), px(9.), t.bg.page, window);
    }
    let water = Bounds::from_corners(
        point(bounds.left(), bounds.top() + bounds.size.height * 0.45),
        bounds.bottom_right(),
    );
    let small = |wave: Wave| Wave {
        length: 120.,
        height: 3.,
        ..wave
    };
    small(FAR).paint(water, t.water.back, window);
    small(NEAR).paint(water, t.water.front, window);
    paint_lane_ropes(water, t.bg.raised, window);
}

fn paint_disc(center: Point<Pixels>, radius: Pixels, color: Hsla, window: &mut Window) {
    let bounds = Bounds::centered_at(center, size(radius * 2., radius * 2.));
    window.paint_quad(fill(bounds, color).corner_radii(radius));
}

/// Four ropes that run away from the viewer towards the middle of the horizon.
fn paint_lane_ropes(water: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    const FLOATS: u8 = 8;
    let middle = water.center().x;
    let horizon = water.top() + px(20.);
    for near in [-0.55, -0.25, 0.25, 0.55] {
        let from = point(middle + water.size.width * near, water.bottom());
        let to = point(middle + water.size.width * near * 0.35, horizon);
        for ix in 0..FLOATS {
            let along = f32::from(ix) / f32::from(FLOATS);
            let center = point(
                from.x + (to.x - from.x) * along,
                from.y + (to.y - from.y) * along,
            );
            paint_disc(center, px(2. - along), color, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_starts_and_ends_at_rest_and_never_leaves_its_space() {
        assert!(swing(0.).abs() < f32::EPSILON);
        assert!(swing(1.).abs() < 1e-6);
        for wave in [FAR, NEAR] {
            for x in 0u16..2000 {
                let y = wave.at(f32::from(x));
                assert!((0. ..=20.).contains(&y), "{y} at {x}");
            }
        }
    }
}
