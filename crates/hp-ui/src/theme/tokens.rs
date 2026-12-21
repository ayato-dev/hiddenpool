//! The colours of both themes (07 §16.1–16.4). The only place colours are written down.

use std::sync::LazyLock;

use gpui_kit::{Hsla, rgb, rgba};

#[derive(Debug, Clone, Copy)]
pub struct Surfaces {
    /// The side menu.
    pub side: Hsla,
    pub page: Hsla,
    /// The right panel, secondary buttons and everything that floats.
    pub raised: Hsla,
    pub field: Hsla,
    /// The current item of the side menu.
    pub selected: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    /// Behind a modal dialog.
    pub scrim: Hsla,
}

/// What HiddenPool is about: water is where something works.
#[derive(Debug, Clone, Copy)]
pub struct WaterColors {
    /// The far wave, a working lane, the chosen answer.
    pub back: Hsla,
    /// The near wave at the bottom of the window.
    pub front: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Texts {
    pub primary: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub on_accent: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Lines {
    /// The floats between rows and the edges of secondary buttons.
    pub rope: Hsla,
    /// Edges a person looks for: fields, switches, radio buttons.
    pub control: Hsla,
    pub focus: Hsla,
}

/// The one colour of actions and of what is on.
#[derive(Debug, Clone, Copy)]
pub struct Accents {
    pub fill: Hsla,
    pub fill_hover: Hsla,
    pub fill_pressed: Hsla,
}

/// The buoy: something went wrong or waits for the person.
#[derive(Debug, Clone, Copy)]
pub struct Signal {
    pub fg: Hsla,
    pub bg: Hsla,
}

#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub bg: Surfaces,
    pub water: WaterColors,
    pub text: Texts,
    pub line: Lines,
    pub accent: Accents,
    pub signal: Signal,
    /// The sun of the day theme and the moon of the night one, in the pictures of the themes.
    pub sky_light: Hsla,
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// `0xRRGGBBAA`.
fn hexa(value: u32) -> Hsla {
    rgba(value).into()
}

pub(super) static DAY: LazyLock<Tokens> = LazyLock::new(|| Tokens {
    bg: Surfaces {
        side: hex(0xD5_EAF1),
        page: hex(0xF5_F9FB),
        raised: hex(0xFF_FFFF),
        field: hex(0xFF_FFFF),
        selected: hex(0xFD_FEFE),
        hover: hex(0xE7_F1F5),
        pressed: hex(0xD8_E8EE),
        scrim: hexa(0x0A28_3661),
    },
    water: WaterColors {
        back: hex(0xC4_E4EE),
        front: hex(0xA9_D6E4),
    },
    text: Texts {
        primary: hex(0x0F_2F3D),
        secondary: hex(0x3B_5866),
        tertiary: hex(0x44_6070),
        on_accent: hex(0xF4_FAFC),
    },
    line: Lines {
        rope: hex(0xB9_D0DA),
        control: hex(0x57_747F),
        focus: hex(0x0B_5F7E),
    },
    accent: Accents {
        fill: hex(0x0B_5F7E),
        fill_hover: hex(0x0A_5470),
        fill_pressed: hex(0x08_4860),
    },
    signal: Signal {
        fg: hex(0xB2_3716),
        bg: hex(0xFC_E3DB),
    },
    sky_light: hex(0xE9_A400),
});

pub(super) static NIGHT: LazyLock<Tokens> = LazyLock::new(|| Tokens {
    bg: Surfaces {
        side: hex(0x0B_2430),
        page: hex(0x0F_2C39),
        raised: hex(0x17_3B4A),
        field: hex(0x0B_2430),
        selected: hex(0x17_404F),
        hover: hex(0x16_3746),
        pressed: hex(0x1D_4454),
        scrim: hexa(0x030E_1499),
    },
    water: WaterColors {
        back: hex(0x17_586F),
        front: hex(0x1F_6E89),
    },
    text: Texts {
        primary: hex(0xE4_F2F6),
        secondary: hex(0xB8_D2DB),
        tertiary: hex(0xB0_CBD5),
        on_accent: hex(0x08_222D),
    },
    line: Lines {
        rope: hex(0x28_505F),
        control: hex(0x8F_B4C1),
        focus: hex(0x8F_D3E8),
    },
    accent: Accents {
        fill: hex(0x8F_D3E8),
        fill_hover: hex(0xA3_DCED),
        fill_pressed: hex(0x7C_C4DA),
    },
    signal: Signal {
        fg: hex(0xFF_B9A3),
        bg: hex(0x4A_2A22),
    },
    sky_light: hex(0xF3_C64B),
});
