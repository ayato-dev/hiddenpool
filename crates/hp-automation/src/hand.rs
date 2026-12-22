//! How a person moves a mouse and types: never twice the same, never in no time.

use std::time::Duration;

use hp_domain::page::Point;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::RngCore as _;

/// A place on a page.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug)]
pub struct Hand(ChaCha8Rng);

impl Hand {
    pub fn new(chance: ChaCha8Rng) -> Self {
        Self(chance)
    }

    /// From nothing to one.
    fn share(&mut self) -> f64 {
        f64::from(self.0.next_u32()) / (f64::from(u32::MAX) + 1.)
    }

    pub fn between(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.share()
    }

    /// In milliseconds.
    pub fn pause(&mut self, from: f64, to: f64) -> Duration {
        Duration::from_secs_f64(self.between(from, to) / 1000.)
    }

    /// Between the character just typed and the next one.
    pub fn rhythm(&mut self, typed: char) -> Duration {
        const USUAL: f64 = 90.;
        const SPREAD: f64 = 0.35;
        // Box and Muller; one minus the share keeps the logarithm away from zero.
        let normal =
            (-2. * (1. - self.share()).ln()).sqrt() * (std::f64::consts::TAU * self.share()).cos();
        let mut pause = (USUAL * (SPREAD * normal).exp()).clamp(35., 300.);
        if typed == ' ' && self.share() < 0.1 {
            pause += self.between(150., 400.);
        }
        Duration::from_secs_f64(pause / 1000.)
    }

    /// Nobody hits the exact middle.
    pub fn inside(&mut self, area: Area) -> Point {
        Point {
            x: area.x + area.width * self.between(0.2, 0.8),
            y: area.y + area.height * self.between(0.2, 0.8),
        }
    }

    /// The way of the mouse to something of this `width`: points and when to be there. It bends
    /// a little, starts and stops softly, and a small thing far away takes longer.
    pub fn way(&mut self, from: Point, to: Point, width: f64) -> Vec<(Duration, Point)> {
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let distance = dx.hypot(dy);
        if distance < 1. {
            return vec![(Duration::ZERO, to)];
        }
        let takes = 80. + 120. * (distance / width.max(1.) + 1.).log2();
        let takes = takes.clamp(120., 900.);
        let side = if self.share() < 0.5 { -1. } else { 1. };
        let mut bend = |along: f64| {
            let aside = side * self.between(0.05, 0.25);
            Point {
                x: from.x + dx * along - dy * aside,
                y: from.y + dy * along + dx * aside,
            }
        };
        let (first, second) = (bend(0.3), bend(0.7));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "between 8 and 40"
        )]
        let steps = (distance / 12.).clamp(8., 40.) as u32;
        let mut way = Vec::new();
        for step in 1..steps {
            let time = f64::from(step) / f64::from(steps);
            let gone = time.powi(3) * (10. - 15. * time + 6. * time.powi(2));
            let left = 1. - gone;
            let on_curve = |a: f64, b: f64, c: f64, d: f64| {
                left.powi(3) * a
                    + 3. * left.powi(2) * gone * b
                    + 3. * left * gone.powi(2) * c
                    + gone.powi(3) * d
            };
            let point = Point {
                x: on_curve(from.x, first.x, second.x, to.x) + self.between(-1., 1.),
                y: on_curve(from.y, first.y, second.y, to.y) + self.between(-1., 1.),
            };
            way.push((Duration::from_secs_f64(takes * time / 1000.), point));
        }
        way.push((Duration::from_secs_f64(takes / 1000.), to));
        way
    }
}

#[cfg(test)]
mod tests {
    use rand_chacha::rand_core::SeedableRng as _;

    use super::*;

    fn hand(seed: u64) -> Hand {
        Hand::new(ChaCha8Rng::seed_from_u64(seed))
    }

    #[test]
    fn a_mouse_comes_where_it_is_wanted_in_a_human_time() {
        let (from, to) = (Point { x: 10., y: 700. }, Point { x: 900., y: 40. });
        for seed in 0..50 {
            let way = hand(seed).way(from, to, 60.);
            let (takes, end) = way.last().unwrap();
            assert_eq!(*end, to);
            assert!((8..=40).contains(&way.len()));
            assert!((120..=900).contains(&takes.as_millis()));
            assert!(way.is_sorted_by(|a, b| a.0 < b.0));
        }
        assert_ne!(hand(1).way(from, to, 60.), hand(2).way(from, to, 60.));
        assert_eq!(hand(1).way(to, to, 60.), [(Duration::ZERO, to)]);
    }

    #[test]
    fn typing_has_a_rhythm() {
        let mut hand = hand(7);
        let mut pauses: Vec<_> = (0..1000).map(|_| hand.rhythm('a').as_millis()).collect();
        pauses.sort_unstable();
        assert!(pauses[0] >= 35 && pauses[999] <= 300);
        assert!((80..100).contains(&pauses[500]), "{}", pauses[500]);
    }

    #[test]
    fn a_click_stays_inside() {
        let area = Area {
            x: 100.,
            y: 50.,
            width: 10.,
            height: 20.,
        };
        let mut hand = hand(3);
        for _ in 0..200 {
            let point = hand.inside(area);
            assert!((102. ..=108.).contains(&point.x) && (54. ..=66.).contains(&point.y));
        }
    }
}
