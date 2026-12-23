//! The icon files of the program are the mark from the code, so they never differ from it.
//! `UPDATE_ICON=1 cargo test -p hp-ui --test icon` draws the files anew.
#![allow(clippy::unwrap_used, reason = "a broken helper must fail its test")]

use std::path::Path;

use hp_ui::Mark;
use image::ExtendedColorType::Rgba8;
use image::ImageEncoder as _;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::png::PngEncoder;

/// The sizes Windows asks for between 100 % and 400 % of scale.
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
/// What a Mac asks for: the name in the file and the side of the picture.
const MAC_SIZES: [(&[u8; 4], u32); 8] = [
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
];

fn is_the_same(name: &str, drawn: &[u8]) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../hp-app/resources");
    let file = folder.join(name);
    if std::env::var_os("UPDATE_ICON").is_some() {
        std::fs::write(&file, drawn).unwrap();
    }
    assert!(std::fs::read(file).unwrap() == drawn, "draw the icon anew");
}

#[test]
fn the_icon_of_the_program_is_its_mark() {
    let frames: Vec<_> = SIZES
        .iter()
        .map(|&size| IcoFrame::as_png(&Mark::rgba(size), size, size, Rgba8).unwrap())
        .collect();
    let mut drawn = Vec::new();
    IcoEncoder::new(&mut drawn).encode_images(&frames).unwrap();
    is_the_same("hiddenpool.ico", &drawn);
}

#[test]
fn the_icon_for_a_mac_is_the_mark_on_a_tile() {
    let mut pictures = Vec::new();
    for (name, size) in MAC_SIZES {
        let mut picture = Vec::new();
        PngEncoder::new(&mut picture)
            .write_image(&tile(size), size, size, Rgba8)
            .unwrap();
        pictures.extend(name);
        pictures.extend(length(&picture));
        pictures.extend(picture);
    }
    let mut drawn = b"icns".to_vec();
    drawn.extend(length(&pictures));
    drawn.extend(pictures);
    is_the_same("hiddenpool.icns", &drawn);
}

/// The length of a part of the file together with its name and the length itself.
fn length(part: &[u8]) -> [u8; 4] {
    u32::try_from(part.len() + 8).unwrap().to_be_bytes()
}

/// The mark on a white tile of the shape and the size every program of a Mac has.
fn tile(size: u32) -> Vec<u8> {
    let scale = (size * 56 + 512) / 1024;
    let side = scale * 10;
    let mark = Mark::rgba(side);
    let margin = (size - side) / 2;
    let mut drawn = Vec::new();
    for (y, x) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))) {
        let of_mark = x
            .checked_sub(margin)
            .zip(y.checked_sub(margin))
            .filter(|&(x, y)| x < side && y < side)
            .map(|(x, y)| (y * side + x) as usize * 4)
            .map(|at| &mark[at..at + 4])
            .filter(|pixel| pixel[3] != 0);
        match of_mark {
            Some(pixel) => drawn.extend(pixel),
            None => drawn.extend([255, 255, 255, share_inside(x, y, size)]),
        }
    }
    drawn
}

/// How much of a pixel the tile covers, from 0 to 255: its edge is smooth.
fn share_inside(x: u32, y: u32, size: u32) -> u8 {
    const PARTS: u32 = 4;
    let half = f64::from(size) / 2.0;
    let radius = half * 824.0 / 1024.0;
    let away = |at: u32, part: u32| {
        let middle = f64::from(at) + (f64::from(part) + 0.5) / f64::from(PARTS);
        ((middle - half) / radius).abs().powi(5)
    };
    let points = (0..PARTS).flat_map(|row| (0..PARTS).map(move |column| (row, column)));
    let inside = points
        .filter(|&(row, column)| away(x, column) + away(y, row) <= 1.0)
        .count();
    u8::try_from(inside * 255 / (PARTS * PARTS) as usize).unwrap()
}
