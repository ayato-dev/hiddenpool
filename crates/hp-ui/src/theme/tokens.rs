//! The colours of both themes (07 §16.1–16.4). The only place colours are written down, apart
//! from the coats of the beasts.

use std::sync::LazyLock;

use gpui_kit::{Hsla, rgb, rgba};

#[derive(Debug, Clone, Copy)]
pub struct Surfaces {
    /// The bar with the sections of the program.
    pub bar: Hsla,
    pub page: Hsla,
    /// Side panels and everything that floats.
    pub cell: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    /// The chosen cell of a list and the chosen answer.
    pub inverse: Hsla,
    /// Behind a modal dialog.
    pub scrim: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Texts {
    pub primary: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub on_inverse: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Lines {
    /// Between cells.
    pub cell: Hsla,
    /// Edges a person looks for, such as a switch that is off.
    pub control: Hsla,
    pub focus: Hsla,
}

/// Yellow: the one thing to press.
#[derive(Debug, Clone, Copy)]
pub struct Accent {
    pub fill: Hsla,
    pub pressed: Hsla,
    pub on: Hsla,
}

/// Something went wrong or waits for the person.
#[derive(Debug, Clone, Copy)]
pub struct Signal {
    pub fg: Hsla,
    pub bg: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub bg: Surfaces,
    pub text: Texts,
    pub line: Lines,
    pub accent: Accent,
    pub signal: Signal,
    pub beast_mask: Hsla,
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// `0xRRGGBBAA`.
fn hexa(value: u32) -> Hsla {
    rgba(value).into()
}

fn yellow() -> Accent {
    Accent {
        fill: hex(0xFF_D21F),
        pressed: hex(0xF0_C000),
        on: hex(0x13_1313),
    }
}

pub(super) static LIGHT: LazyLock<Tokens> = LazyLock::new(|| Tokens {
    bg: Surfaces {
        bar: hex(0xEC_EDEA),
        page: hex(0xFF_FFFF),
        cell: hex(0xF6_F7F5),
        hover: hex(0xF1_F2EF),
        pressed: hex(0xE3_E4E0),
        inverse: hex(0x13_1313),
        scrim: hexa(0x1313_1373),
    },
    text: Texts {
        primary: hex(0x13_1313),
        secondary: hex(0x54_554F),
        tertiary: hex(0x64_655F),
        on_inverse: hex(0xFF_FFFF),
    },
    line: Lines {
        cell: hex(0xDC_DDD8),
        control: hex(0x6B_6C66),
        focus: hex(0x22_57E7),
    },
    accent: yellow(),
    signal: Signal {
        fg: hex(0xC0_2C19),
        bg: hex(0xFB_E2DC),
    },
    beast_mask: hex(0x13_1313),
});

pub(super) static DARK: LazyLock<Tokens> = LazyLock::new(|| Tokens {
    bg: Surfaces {
        bar: hex(0x1A_1A19),
        page: hex(0x11_1111),
        cell: hex(0x19_1918),
        hover: hex(0x20_201F),
        pressed: hex(0x2B_2B29),
        inverse: hex(0xF5_F5F1),
        scrim: hexa(0x0505_059E),
    },
    text: Texts {
        primary: hex(0xF5_F5F1),
        secondary: hex(0xBB_BCB5),
        tertiary: hex(0x9C_9D95),
        on_inverse: hex(0x13_1313),
    },
    line: Lines {
        cell: hex(0x2E_2E2C),
        control: hex(0x96_978F),
        focus: hex(0x82_A6FF),
    },
    accent: yellow(),
    signal: Signal {
        fg: hex(0xFF_8A73),
        bg: hex(0x45_211A),
    },
    beast_mask: hex(0xF5_F5F1),
});
