//! Every text can be read on every surface it may stand on, in both themes (07 §16.7).
#![cfg(windows)]

use gpui_kit::{Hsla, Rgba};
use hp_ui::{ThemeMode, Tone};

const TEXT: f32 = 4.5;
const EDGE: f32 = 3.0;

fn luminance(color: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = color.into();
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn black_on_white_is_21() {
    let (black, white) = (gpui_kit::rgb(0).into(), gpui_kit::rgb(0xFF_FFFF).into());
    assert!((contrast(black, white) - 21.).abs() < 0.01);
}

#[test]
fn texts_and_edges_stand_out_on_every_surface() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let t = mode.tokens();
        let surfaces = [
            ("ground", t.bg.ground),
            ("island", t.bg.island),
            ("field", t.bg.field),
            ("hover", t.bg.hover),
        ];
        let inks = [
            ("primary", t.text.primary, TEXT),
            ("secondary", t.text.secondary, TEXT),
            ("tertiary", t.text.tertiary, TEXT),
            ("signal", t.signal.fg, TEXT),
            ("control", t.line.control, EDGE),
            ("focus", t.line.focus, EDGE),
        ];
        for (surface, background) in surfaces {
            for (ink, color, least) in inks {
                let found = contrast(color, background);
                assert!(found >= least, "{mode:?}: {ink} on {surface} is {found:.2}");
            }
        }
        for (name, color, background) in [
            ("on accent", t.accent.on, t.accent.fill),
            ("on accent under the pointer", t.accent.on, t.accent.hover),
            ("signal on its ground", t.signal.fg, t.signal.bg),
            ("words on signal", t.text.primary, t.signal.bg),
            ("good on its ground", t.good.fg, t.good.bg),
            ("chosen answer", t.text.primary, t.bg.chosen),
        ] {
            let found = contrast(color, background);
            assert!(found >= TEXT, "{mode:?}: {name} is {found:.2}");
        }
    }
}

#[test]
fn no_text_is_pure_black() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let t = mode.tokens();
        for color in [t.text.primary, t.bg.island, t.accent.fill, t.accent.on] {
            assert!(luminance(color) > 0.);
        }
    }
}

#[test]
fn the_icon_of_every_tile_can_be_made_out() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        for tone in Tone::ALL {
            for (ground, icon) in [tone.quiet(mode.tokens()), tone.full()] {
                let found = contrast(icon, ground);
                assert!(found >= EDGE, "{mode:?}: {tone:?} is {found:.2}");
            }
        }
    }
}
