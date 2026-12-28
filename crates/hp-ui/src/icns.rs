//! Icons in one file, as a Mac wants them.

use image::ExtendedColorType::Rgba8;
use image::ImageEncoder as _;
use image::codecs::png::PngEncoder;

/// What a Mac asks for: the name in the file and the side of the picture.
const SIZES: [([u8; 4], u32); 8] = [
    (*b"ic11", 32),
    (*b"ic12", 64),
    (*b"ic07", 128),
    (*b"ic13", 256),
    (*b"ic08", 256),
    (*b"ic14", 512),
    (*b"ic09", 512),
    (*b"ic10", 1024),
];

/// The icon in every size up to the `largest`. `draw` gives the rows of RGBA for a side.
pub(crate) fn file(largest: u32, draw: impl Fn(u32) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let mut pictures = Vec::new();
    for (name, side) in SIZES.into_iter().filter(|(_, side)| *side <= largest) {
        let mut picture = Vec::new();
        PngEncoder::new(&mut picture)
            .write_image(&draw(side)?, side, side, Rgba8)
            .ok()?;
        pictures.extend(part(name, &picture)?);
    }
    part(*b"icns", &pictures)
}

/// A part of the file: its name, how long it is with these two, and what it holds.
fn part(name: [u8; 4], content: &[u8]) -> Option<Vec<u8>> {
    let length = u32::try_from(content.len() + 8).ok()?;
    Some([&name, &length.to_be_bytes(), content].concat())
}
