//! The colours of both themes (07 §16.1–16.4). The only place colours are written down, apart
//! from the pictures of profiles and the marks of browsers.

use std::sync::LazyLock;

use gpui_kit::{Hsla, Rgba, rgb, rgba};

/// Islands on a darker ground: a block differs from its neighbour by its tone and the air
/// around it, never by a line.
#[derive(Debug, Clone, Copy)]
pub struct Surfaces {
    /// The window itself, seen between the islands.
    pub ground: Hsla,
    pub island: Hsla,
    /// What lies on an island: a field, a button, the row that is open.
    pub field: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    /// The chosen answer among others.
    pub chosen: Hsla,
    /// Behind a window in the middle.
    pub scrim: Hsla,
}

impl Surfaces {
    /// What floats over an island and the fields on it, such as a menu, and a line of it under
    /// the pointer. White already is the lightest there is; in the dark it has to be lighter than
    /// what it lies on to be seen.
    pub(crate) fn pop(&self) -> (Hsla, Hsla) {
        if self.island.l > 0.5 {
            (self.island, self.hover)
        } else {
            (self.hover, self.pressed)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Texts {
    pub primary: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Lines {
    /// Edges a person looks for, such as a switch that is off.
    pub control: Hsla,
    pub focus: Hsla,
}

/// The one thing to press: black on a light screen, white on a dark one.
#[derive(Debug, Clone, Copy)]
pub struct Accent {
    pub fill: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub on: Hsla,
}

impl Accent {
    /// Left alone, under the pointer and pressed.
    pub(crate) fn grounds(&self) -> [Hsla; 3] {
        [self.fill, self.hover, self.pressed]
    }
}

/// A meaning: its words and the ground under them.
#[derive(Debug, Clone, Copy)]
pub struct Signal {
    pub fg: Hsla,
    pub bg: Hsla,
}

/// The dots of groups and stages. A name always stands next to them.
#[derive(Debug, Clone, Copy)]
pub struct Labels {
    pub gray: Hsla,
    pub green: Hsla,
    pub blue: Hsla,
    pub plum: Hsla,
    pub red: Hsla,
    pub orange: Hsla,
    pub yellow: Hsla,
    pub brown: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub bg: Surfaces,
    pub text: Texts,
    pub line: Lines,
    pub accent: Accent,
    /// Something went wrong or waits for the person.
    pub signal: Signal,
    /// Something works right now.
    pub good: Signal,
    pub label: Labels,
    is_dark: bool,
}

/// The colour a section of the program is known by, the same in both themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Lilac,
    Mint,
    Rose,
    Sky,
    Teal,
    Peach,
    Sand,
}

impl Tone {
    pub const ALL: [Self; 7] = [
        Self::Lilac,
        Self::Mint,
        Self::Rose,
        Self::Sky,
        Self::Teal,
        Self::Peach,
        Self::Sand,
    ];

    #[must_use]
    pub fn color(self) -> Hsla {
        hex(match self {
            Self::Lilac => 0xBD_A8FF,
            Self::Mint => 0x75_E08C,
            Self::Rose => 0xFF_9DB5,
            Self::Sky => 0x7C_C7FF,
            Self::Teal => 0x5F_E3D2,
            Self::Peach => 0xFF_B35C,
            Self::Sand => 0xCF_CFCF,
        })
    }

    /// The ground of a quiet tile on an island, and its icon.
    #[must_use]
    pub fn quiet(self, t: &Tokens) -> (Hsla, Hsla) {
        let color = self.color();
        let ground = blend(color, t.bg.island, if t.is_dark { 0.20 } else { 0.30 });
        let icon = if t.is_dark {
            color
        } else {
            blend(color, hex(0x10_1010), 0.45)
        };
        (ground, icon)
    }

    /// The ground of a full tile, and its icon.
    #[must_use]
    pub fn full(self) -> (Hsla, Hsla) {
        (self.color(), hex(0x12_1212))
    }
}

/// `share` of `color` over `under`.
pub(crate) fn blend(color: Hsla, under: Hsla, share: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (color.into(), under.into());
    let mix = |a: f32, b: f32| a.mul_add(share, b * (1. - share));
    Rgba {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: 1.,
    }
    .into()
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// `0xRRGGBBAA`.
fn hexa(value: u32) -> Hsla {
    rgba(value).into()
}

fn labels() -> Labels {
    Labels {
        gray: hex(0x9B_9B9B),
        green: hex(0x35_C25E),
        blue: hex(0x3F_8CFF),
        plum: hex(0xA6_78F5),
        red: hex(0xF0_524B),
        orange: hex(0xFF_8A2B),
        yellow: hex(0xF2_B705),
        brown: hex(0xA9_744F),
    }
}

pub(super) static LIGHT: LazyLock<Tokens> = LazyLock::new(|| Tokens {
    bg: Surfaces {
        ground: hex(0xEB_EBEB),
        island: hex(0xFF_FFFF),
        field: hex(0xF3_F3F3),
        hover: hex(0xE8_E8E8),
        pressed: hex(0xDC_DCDC),
        chosen: hex(0xFF_FFFF),
        scrim: hexa(0x1212_1261),
    },
    text: Texts {
        primary: hex(0x12_1212),
        secondary: hex(0x4A_4A4A),
        tertiary: hex(0x5B_5B5B),
    },
    line: Lines {
        control: hex(0x7A_7A7A),
        focus: hex(0x22_57E7),
    },
    accent: Accent {
        fill: hex(0x12_1212),
        hover: hex(0x33_3333),
        pressed: hex(0x4C_4C4C),
        on: hex(0xFF_FFFF),
    },
    signal: Signal {
        fg: hex(0xB4_2626),
        bg: hex(0xFF_E7E4),
    },
    good: Signal {
        fg: hex(0x0E_7A33),
        bg: hex(0xDC_F8E2),
    },
    label: labels(),
    is_dark: false,
});

pub(super) static DARK: LazyLock<Tokens> = LazyLock::new(|| Tokens {
    bg: Surfaces {
        ground: hex(0x09_0909),
        island: hex(0x16_1616),
        field: hex(0x20_2020),
        hover: hex(0x2B_2B2B),
        pressed: hex(0x38_3838),
        chosen: hex(0x3E_3E3E),
        scrim: hexa(0x0404_04B0),
    },
    text: Texts {
        primary: hex(0xF5_F5F5),
        secondary: hex(0xC4_C4C4),
        tertiary: hex(0xA8_A8A8),
    },
    line: Lines {
        control: hex(0x8C_8C8C),
        focus: hex(0x82_A6FF),
    },
    accent: Accent {
        fill: hex(0xF5_F5F5),
        hover: hex(0xD9_D9D9),
        pressed: hex(0xBB_BBBB),
        on: hex(0x12_1212),
    },
    signal: Signal {
        fg: hex(0xFF_8A80),
        bg: hex(0x3A_1F1D),
    },
    good: Signal {
        fg: hex(0x75_E08C),
        bg: hex(0x1B_3522),
    },
    label: labels(),
    is_dark: true,
});
