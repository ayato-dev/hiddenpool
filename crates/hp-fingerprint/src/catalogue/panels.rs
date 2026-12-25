//! The screens of laptops and the monitors on desks.

/// A real screen and the scales people look at it with.
#[derive(Debug, Clone, Copy)]
pub struct Panel {
    /// In physical pixels.
    pub width: u32,
    pub height: u32,
    /// In ten-thousandths, the usual one first.
    pub scales: &'static [u16],
    /// Otherwise it stands on a desk.
    pub is_in_laptops: bool,
}

const fn on_desks(width: u32, height: u32, scales: &'static [u16]) -> Panel {
    Panel {
        width,
        height,
        scales,
        is_in_laptops: false,
    }
}

const fn in_laptops(width: u32, height: u32, scales: &'static [u16]) -> Panel {
    Panel {
        is_in_laptops: true,
        ..on_desks(width, height, scales)
    }
}

pub const PANELS: [Panel; 20] = [
    on_desks(1280, 1024, &[10_000]),
    on_desks(1366, 768, &[10_000]),
    in_laptops(1366, 768, &[10_000]),
    on_desks(1440, 900, &[10_000]),
    on_desks(1600, 900, &[10_000]),
    in_laptops(1600, 900, &[10_000]),
    on_desks(1680, 1050, &[10_000]),
    on_desks(1920, 1080, &[10_000, 12_500]),
    in_laptops(1920, 1080, &[12_500, 15_000, 10_000]),
    on_desks(1920, 1200, &[10_000]),
    in_laptops(1920, 1200, &[15_000, 12_500, 10_000]),
    in_laptops(2160, 1440, &[15_000]),
    on_desks(2560, 1080, &[10_000]),
    on_desks(2560, 1440, &[10_000, 12_500]),
    in_laptops(2560, 1440, &[15_000]),
    in_laptops(2560, 1600, &[15_000, 20_000]),
    in_laptops(2880, 1800, &[20_000, 17_500, 15_000]),
    on_desks(3440, 1440, &[10_000]),
    on_desks(3840, 2160, &[15_000, 10_000, 12_500, 20_000]),
    in_laptops(3840, 2160, &[25_000, 20_000]),
];

/// Screens as pages see them where the browser shows the real scale: a profile of this computer, and
/// every device in Firefox. The largest last.
pub const MONITORS: [(u32, u32); 14] = [
    (1280, 720),
    (1280, 800),
    (1366, 768),
    (1440, 900),
    (1536, 864),
    (1600, 900),
    (1680, 1050),
    (1920, 1080),
    (1920, 1200),
    (2048, 1152),
    (2560, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
];
