//! The icons of the program and of the disk image.

use image::ExtendedColorType::Rgba8;
use image::ImageEncoder as _;
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::png::PngEncoder;

use super::file;
use crate::Mark;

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

/// The disk image on the desktop of a Mac: the mark hides in a pool, and the pool is in a disk.
/// The mark is behind the water and in front of the air.
const DISK: [&str; 20] = [
    "  wwwwwwwwwwww  ",
    " wwwwwwwwwwwwww ",
    "wwaaaaaaaaaaaaww",
    "wwaaaaaaaaaaaaww",
    "wwaaaaaaaaaaaaww",
    "wwaaaaaaaaaaaaww",
    "wwaaaaaaaaaaaaww",
    "wwaaaaaaaaaaaaww",
    "wwaaaaaaaaaaaaww",
    "ww~~~~aaaa~~~~ww",
    "ww~~~~~~~~~~~~ww",
    "ww~~--~~~~~~~~ww",
    "ww~~~~~~~~--~~ww",
    "ww~-~~~~-~~~~~ww",
    "ww============ww",
    "wwwwwwwwwwwwwwww",
    "gggggggggggggggg",
    "ggggggggggggg*gg",
    " gggggggggggggg ",
    "  gggggggggggg  ",
];
/// Where the mark begins in it, across and down. Their pixels are of one size.
const MARK_AT: (usize, usize) = (3, 3);

fn is_the_same(path: &str, drawn: &[u8]) {
    let is_same = file(path, || drawn.to_vec()) == drawn;
    assert!(is_same, "draw {path} anew");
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
fn the_icon_of_the_disk_image_is_the_mark_in_a_pool() {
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

fn disk(size: u32) -> Vec<u8> {
    // In halves of a pixel: a whole one is too little for the smallest picture.
    let cell = match size {
        32 => 3,
        _ => (size * 46 + 512) / 1024 * 2,
    };
    let columns = u32::try_from(DISK[0].len()).unwrap();
    let rows = u32::try_from(DISK.len()).unwrap();
    let (left, top) = (size - columns * cell / 2, size - rows * cell / 2);
    let mark = Mark::rgba(10);
    let color = |x: u32, y: u32| {
        let column = x.checked_sub(left)? / cell;
        let row = y.checked_sub(top)? / cell;
        disk_color(&mark, column as usize, row as usize)
    };
    let mut drawn = Vec::new();
    for (y, x) in (0..size).flat_map(|y| (0..size).map(move |x| (y, x))) {
        let halves = [(0, 0), (1, 0), (0, 1), (1, 1)];
        let halves = halves.map(|(right, down)| color(x * 2 + right, y * 2 + down));
        let there: Vec<[u8; 3]> = halves.into_iter().flatten().collect();
        let count = u32::try_from(there.len()).unwrap();
        let middle = |part: usize| {
            let sum: u32 = there.iter().map(|color| u32::from(color[part])).sum();
            u8::try_from(sum / count.max(1)).unwrap()
        };
        let covered = u8::try_from(count * 255 / 4).unwrap();
        drawn.extend([middle(0), middle(1), middle(2), covered]);
    }
    drawn
}

/// `None`: there is nothing of the disk.
fn disk_color(mark: &[u8], column: usize, row: usize) -> Option<[u8; 3]> {
    let of_mark = || {
        let column = column
            .checked_sub(MARK_AT.0)
            .filter(|column| *column < 10)?;
        let row = row.checked_sub(MARK_AT.1).filter(|row| *row < 10)?;
        let pixel = &mark[(row * 10 + column) * 4..][..4];
        (pixel[3] != 0).then(|| [pixel[0], pixel[1], pixel[2]])
    };
    Some(match DISK.get(row)?.as_bytes().get(column)? {
        b'w' => [255, 255, 255],
        b'g' => [222, 222, 222],
        b'*' => [34, 197, 94],
        b'a' => of_mark().unwrap_or([211, 240, 246]),
        b'~' => [37, 183, 211],
        b'-' => [125, 217, 233],
        b'=' => [30, 151, 174],
        _ => return None,
    })
}
