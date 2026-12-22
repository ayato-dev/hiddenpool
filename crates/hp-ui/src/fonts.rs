//! Onest, the typeface of the interface (07 §16.8). It travels inside the program: a person
//! never installs it.

use std::borrow::Cow;

use gpui_kit::{App, Result};

const FACES: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Onest-Medium.ttf"),
    include_bytes!("../assets/fonts/Onest-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Onest-Bold.ttf"),
];

pub(crate) fn load(cx: &App) -> Result<()> {
    cx.text_system()
        .add_fonts(FACES.into_iter().map(Cow::Borrowed).collect())
}
