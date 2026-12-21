//! The icon file of the program is the beast from the code, so the two never differ.
//! `UPDATE_ICON=1 cargo test -p hp-ui --test icon` draws the file anew.
#![cfg(windows)]

use hp_ui::Beast;
use image::ExtendedColorType::Rgba8;
use image::codecs::ico::{IcoEncoder, IcoFrame};

const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../hp-app/resources/hiddenpool.ico"
);
/// The sizes Windows asks for between 100 % and 400 % of scale.
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

#[test]
fn the_icon_of_the_program_is_the_beast() {
    let frames: Vec<_> = SIZES
        .iter()
        .map(|&size| IcoFrame::as_png(&Beast::MARK.rgba(size), size, size, Rgba8).unwrap())
        .collect();
    let mut drawn = Vec::new();
    IcoEncoder::new(&mut drawn).encode_images(&frames).unwrap();
    if std::env::var_os("UPDATE_ICON").is_some() {
        std::fs::write(FILE, &drawn).unwrap();
    }
    assert!(std::fs::read(FILE).unwrap() == drawn, "draw the icon anew");
}
