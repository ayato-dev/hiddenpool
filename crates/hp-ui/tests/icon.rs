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

/// The pictures for a Mac are laid out on a square of this side, whatever their size.
const SQUARE: u32 = 1024;
const WHITE: [u8; 3] = [255; 3];

/// `path` from the root of the repository.
fn is_the_same(path: &str, drawn: &[u8]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join(path);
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
    is_the_same("crates/hp-app/resources/hiddenpool.ico", &drawn);
}

#[test]
fn the_icon_for_a_mac_is_the_mark_on_a_tile() {
    is_the_same("crates/hp-app/resources/hiddenpool.icns", &icns(tile));
}

#[test]
fn the_icon_of_the_disk_image_is_the_mark_on_a_disk() {
    is_the_same("installer/macos/disk.icns", &icns(disk));
}

fn icns(draw: fn(u32) -> Vec<u8>) -> Vec<u8> {
    let mut pictures = Vec::new();
    for (name, size) in MAC_SIZES {
        let mut picture = Vec::new();
        PngEncoder::new(&mut picture)
            .write_image(&draw(size), size, size, Rgba8)
            .unwrap();
        pictures.extend(name);
        pictures.extend(length(&picture));
        pictures.extend(picture);
    }
    let mut file = b"icns".to_vec();
    file.extend(length(&pictures));
    file.extend(pictures);
    file
}

/// The length of a part of the file together with its name and the length itself.
fn length(part: &[u8]) -> [u8; 4] {
    u32::try_from(part.len() + 8).unwrap().to_be_bytes()
}

/// The mark on a white tile of the shape and the size every program of a Mac has.
fn tile(size: u32) -> Vec<u8> {
    let is_inside = |x: f64, y: f64| {
        let away = |at: f64| ((at - 512.) / 412.).abs().powi(5);
        away(x) + away(y) <= 1.
    };
    with_mark(size, 56, 512, |x, y| (WHITE, share(x, y, size, is_inside)))
}

/// The mark on a disk with a green light, as large as the disks macOS draws.
fn disk(size: u32) -> Vec<u8> {
    const HALF: (f64, f64) = (362., 436.);
    const CORNER: f64 = 112.;
    /// Where the front of the disk begins, and the light on it.
    const FRONT: f64 = 820.;
    const FRONT_COLOR: [u8; 3] = [228; 3];
    const LIGHT: (f64, f64) = (770., 884.);
    const LIGHT_HALF: f64 = 18.;
    const LIGHT_COLOR: [u8; 3] = [34, 197, 94];

    let is_inside = |x: f64, y: f64| {
        let beyond = |at: f64, half: f64| ((at - 512.).abs() - half + CORNER).max(0.);
        beyond(x, HALF.0).hypot(beyond(y, HALF.1)) <= CORNER
    };
    with_mark(size, 50, 448, |x, y| {
        let middle = |at: u32| place(at, 0.5, size);
        let is_light = |at: u32, light: f64| (middle(at) - light).abs() <= LIGHT_HALF;
        let color = if is_light(x, LIGHT.0) && is_light(y, LIGHT.1) {
            LIGHT_COLOR
        } else if middle(y) >= FRONT {
            FRONT_COLOR
        } else {
            WHITE
        };
        (color, share(x, y, size, is_inside))
    })
}

/// The mark over the `ground`, which tells the colour of a pixel and how much of it is covered.
/// `pixel` is the side of a pixel of the mark and `middle` its height, both on the square.
fn with_mark(
    size: u32,
    pixel: u32,
    middle: u32,
    ground: impl Fn(u32, u32) -> ([u8; 3], u8),
) -> Vec<u8> {
    let side = (size * pixel + SQUARE / 2) / SQUARE * 10;
    let mark = Mark::rgba(side);
    let (left, top) = ((size - side) / 2, size * middle / SQUARE - side / 2);
    let mut drawn = Vec::new();
    for (y, x) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))) {
        let of_mark = x
            .checked_sub(left)
            .zip(y.checked_sub(top))
            .filter(|&(x, y)| x < side && y < side)
            .map(|(x, y)| (y * side + x) as usize * 4)
            .map(|at| &mark[at..at + 4])
            .filter(|pixel| pixel[3] != 0);
        if let Some(pixel) = of_mark {
            drawn.extend(pixel);
        } else {
            let (color, covered) = ground(x, y);
            drawn.extend(color);
            drawn.push(covered);
        }
    }
    drawn
}

/// Where a part of a pixel lies on the square.
fn place(at: u32, part: f64, size: u32) -> f64 {
    (f64::from(at) + part) * f64::from(SQUARE) / f64::from(size)
}

/// How much of a pixel a shape covers, from 0 to 255: its edge is smooth.
fn share(x: u32, y: u32, size: u32, is_inside: impl Fn(f64, f64) -> bool) -> u8 {
    const PARTS: u32 = 4;
    let part = |part: u32| (f64::from(part) + 0.5) / f64::from(PARTS);
    let points = (0..PARTS).flat_map(|row| (0..PARTS).map(move |column| (row, column)));
    let inside = points
        .filter(|&(row, column)| is_inside(place(x, part(column), size), place(y, part(row), size)))
        .count();
    u8::try_from(inside * 255 / (PARTS * PARTS) as usize).unwrap()
}
