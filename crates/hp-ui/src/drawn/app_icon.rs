//! The icons of open browsers. The program draws them itself, so nothing of them is stored but a
//! sheet with a few.

use gpui_kit::rgb;
use image::{ImageFormat, RgbaImage, imageops};

use super::file;
use crate::{AppIcon, Figure, Logo, Picture};

/// Beasts and signs with numbers of every length, each with both logos.
fn icons() -> Vec<AppIcon> {
    let [blue, yellow, gray] = [0x3F_8CFF, 0xF2_B705, 0x9B_9B9B].map(|color| rgb(color).into());
    let pictures = [
        (Picture::from_id("shop"), Some("12")),
        (Picture::chosen(Figure::Crown, blue, "mail"), Some("104")),
        (Picture::chosen(Figure::Horns, yellow, "work"), Some("7")),
        (Picture::chosen(Figure::Globe, gray, "work"), None),
    ];
    let icons = pictures.into_iter().flat_map(|(picture, number)| {
        [Logo::Chrome, Logo::Firefox].map(|logo| AppIcon {
            picture,
            logo: Some(logo),
            number: number.map(str::to_owned),
        })
    });
    icons.collect()
}

fn in_the_taskbar(icon: &AppIcon, side: u32) -> RgbaImage {
    RgbaImage::from_raw(side, side, icon.rgba(side).unwrap()).unwrap()
}

/// The pictures in the file for a Mac.
fn in_the_dock(icon: &AppIcon) -> Vec<RgbaImage> {
    let file = icon.icns().unwrap();
    let mut pictures = Vec::new();
    let mut rest = &file[8..];
    while !rest.is_empty() {
        let length = u32::from_be_bytes(rest[4..8].try_into().unwrap());
        let (picture, after) = rest.split_at(length as usize);
        pictures.push(image::load_from_memory(&picture[8..]).unwrap().to_rgba8());
        rest = after;
    }
    pictures
}

#[test]
fn the_icons_of_browsers_look_as_they_did() {
    const PATH: &str = "crates/hp-ui/src/drawn/app_icons.png";
    let icons = icons();
    let columns = u32::try_from(icons.len()).unwrap();
    let mut drawn = RgbaImage::new(columns * 128, 16 + 24 + 96 + 128);
    for (column, icon) in (0..).zip(&icons) {
        let mut docked = in_the_dock(icon).into_iter();
        let docked = docked.find(|one| one.width() == 128).unwrap();
        let in_the_taskbar = [16, 24, 96].map(|side| in_the_taskbar(icon, side));
        let mut top = 0;
        for picture in in_the_taskbar.into_iter().chain([docked]) {
            imageops::replace(&mut drawn, &picture, column * 128, top);
            top += i64::from(picture.height());
        }
    }
    let known = file(PATH, || {
        let mut file = std::io::Cursor::new(Vec::new());
        drawn.write_to(&mut file, ImageFormat::Png).unwrap();
        file.into_inner()
    });
    let known = image::load_from_memory(&known).unwrap().to_rgba8();
    assert_eq!(drawn.dimensions(), known.dimensions());
    // Processors round in ways of their own.
    let mut parts = drawn.iter().zip(known.iter());
    assert!(
        parts.all(|(one, other)| one.abs_diff(*other) <= 3),
        "draw {PATH} anew"
    );
}

/// The Dock would show an icon with more on it larger than its neighbours.
#[test]
fn an_icon_in_the_dock_stays_on_its_plate() {
    for icon in icons() {
        let pictures = in_the_dock(&icon);
        let sides: Vec<_> = pictures.iter().map(RgbaImage::width).collect();
        assert_eq!(sides, [32, 64, 128, 256, 256]);
        for picture in pictures {
            let side = picture.width();
            let edge = side * 100 / 1024;
            let is_on_plate = |at: u32| (edge..side - edge).contains(&at);
            let mut outside = picture
                .enumerate_pixels()
                .filter(|(x, y, _)| !is_on_plate(*x) || !is_on_plate(*y));
            assert!(outside.all(|(_, _, color)| color[3] == 0), "{side}");
            assert_eq!(picture[(side / 2, side / 4)][3], 255);
        }
    }
}

/// Every digit would be lost without the typeface.
#[test]
fn a_number_is_written_on_the_icon_in_the_dock() {
    let white = |number: Option<&str>| {
        let icon = AppIcon {
            picture: Picture::from_id("shop"),
            logo: None,
            number: number.map(str::to_owned),
        };
        let mut icons = in_the_dock(&icon).into_iter();
        let mut icon = icons.find(|one| one.width() == 128).unwrap();
        let corner = imageops::crop(&mut icon, 18, 76, 48, 32).to_image();
        corner.pixels().filter(|pixel| pixel.0 == [255; 4]).count()
    };
    assert_eq!(white(None), 0);
    let numbers = ["7", "12", "104"].map(|number| white(Some(number)));
    assert!(numbers.into_iter().all(|count| count > 60), "{numbers:?}");
}
