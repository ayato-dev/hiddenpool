//! What moves behind the icons when somebody opens the disk image for a Mac: the pool lives, and
//! the mark hops from the program into the folder it belongs to. Finder plays an animated PNG
//! behind a window; whoever cannot shows its first picture. The places of the icons are those in
//! `installer/macos/image.py`.

use std::io::Cursor;
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::{Hsla, Pixels, Rgba, px};

use super::file;
use crate::components::crowd::{BEAT, COLUMNS, Crowd, Idle, Look, MARK, MARK_AT, MEMBERS, Mood};
use crate::components::pool::Places;
use crate::motion::hop;
use crate::picture::{Mark, Picture, Portrait, drawn};
use crate::theme::{ThemeMode, blend};

/// The picture is twice as large as the window, for sharp screens.
const SCALE: u32 = 2;
const WIDTH: u32 = 660 * SCALE;
const HEIGHT: u32 = 440 * SCALE;
/// Of a sharp screen, in pixels to the metre.
const DENSITY: u32 = 5669;

const FRAME: Duration = Duration::from_millis(50);
/// It begins in the middle of the way, so that its first picture tells what to do.
const FIRST: u32 = 69;

const BEAST: u16 = 64;
const POOL_TOP: i32 = 32;

/// Where the middles of both icons lie, and how the mark gets from one to the other.
const PROGRAM: f32 = 170. * 2.;
const FOLDER: f32 = 490. * 2.;
const ICONS: f32 = 288. * 2.;
const LEAVES: Duration = Duration::from_millis(2000);
const HOP: Duration = Duration::from_millis(420);
const HOPS: u8 = 6;
const HOP_HEIGHT: f32 = 48.;
const HOPPER: u32 = 80;

/// The way is marked where the mark lands, and what it has passed is dark for a while.
const SIGN: [&str; 7] = ["#", "##", "###", "####", "###", "##", "#"];
const SIGNS: [u8; 3] = [2, 3, 4];
const SIGN_PIXEL: i32 = 8;
const FADES_AFTER: Duration = Duration::from_millis(900);

/// So many parts of a pixel tell how much of it is covered.
const PARTS: u16 = 16;

/// How much of every pixel the plate under a beast covers: a square with round corners.
static PLATE: LazyLock<Vec<u16>> = LazyLock::new(|| {
    let half = f32::from(BEAST) / 2.;
    let radius = Portrait::radius(px(f32::from(BEAST))) / px(1.);
    let beyond = |at: u16, part: u16| {
        let place = f32::from(at) + (f32::from(part) + 0.5) / 4.;
        ((place - half).abs() - half + radius).max(0.)
    };
    let covered = |x, y| {
        let parts = (0..PARTS).map(|part| (part % 4, part / 4));
        let inside = parts
            .filter(|&(across, down)| beyond(x, across).hypot(beyond(y, down)) <= radius)
            .count();
        u16::try_from(inside).unwrap()
    };
    let places = (0..BEAST).flat_map(|y| (0..BEAST).map(move |x| (x, y)));
    places.map(|(x, y)| covered(x, y)).collect()
});

/// The white tile of the program has to be seen on it. Finder has no other picture for a dark
/// theme.
fn ground() -> Hsla {
    ThemeMode::Light.tokens().bg.field
}

struct Canvas(Vec<u8>);

#[allow(
    clippy::cast_possible_truncation,
    reason = "all of it is on the picture"
)]
fn whole(length: f32) -> i32 {
    length.round() as i32
}

fn length(length: Pixels) -> i32 {
    whole(length / px(1.))
}

fn bytes(color: Hsla) -> [u8; 3] {
    let Rgba { r, g, b, .. } = color.into();
    [r, g, b].map(|part| u8::try_from(whole(part * 255.)).unwrap())
}

impl Canvas {
    fn new() -> Self {
        Self(bytes(ground()).repeat((WIDTH * HEIGHT) as usize))
    }

    fn pixel(&mut self, x: i32, y: i32) -> &mut [u8] {
        let (x, y) = (u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
        &mut self.0[((y * WIDTH + x) * 3) as usize..][..3]
    }

    fn square(&mut self, (left, top): (i32, i32), side: i32, color: [u8; 3]) {
        for (y, x) in (0..side).flat_map(|y| (0..side).map(move |x| (y, x))) {
            self.pixel(left + x, top + y).copy_from_slice(&color);
        }
    }

    fn plate(&mut self, (left, top): (i32, i32), color: [u8; 3]) {
        let side = usize::from(BEAST);
        for (at, &covered) in PLATE.iter().enumerate() {
            let (x, y) = (at % side, at / side);
            let (x, y) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            for (under, over) in self.pixel(left + x, top + y).iter_mut().zip(color) {
                let mixed = u16::from(over) * covered + u16::from(*under) * (PARTS - covered);
                *under = u8::try_from(mixed / PARTS).unwrap();
            }
        }
    }

    fn beast(&mut self, (left, top): (i32, i32), picture: Picture, is_awake: bool) {
        let body = picture.color();
        self.plate((left, top), bytes(Portrait::plate(body, ground())));
        let pixel = length(drawn(px(f32::from(BEAST)))) / 10;
        let margin = (i32::from(BEAST) - pixel * 10) / 2;
        for (row, column) in (0..10).flat_map(|row| (0..10).map(move |column| (row, column))) {
            if let Some(part) = picture.part(column, row, is_awake) {
                let (x, y) = (i32::from(column) * pixel, i32::from(row) * pixel);
                let at = (left + margin + x, top + margin + y);
                self.square(at, pixel, bytes(part.color(body)));
            }
        }
    }

    fn mark(&mut self, (left, top): (i32, i32), side: u32, is_awake: bool, looks_right: bool) {
        let mark = Mark::raster(side, is_awake, looks_right);
        for (at, pixel) in (0..).zip(mark.chunks(4)).filter(|(_, pixel)| pixel[3] != 0) {
            let (x, y) = (at % side, at / side);
            let (x, y) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            self.pixel(left + x, top + y).copy_from_slice(&pixel[..3]);
        }
    }
}

/// Everybody at one moment of the round.
fn picture(moment: Duration) -> Canvas {
    let mut canvas = Canvas::new();
    signs(&mut canvas, moment);
    pool(&mut canvas, moment);
    let hopped = moment.checked_sub(LEAVES);
    if let Some(hopped) = hopped.filter(|hopped| *hopped < HOP * u32::from(HOPS)) {
        let hops = hopped.div_duration_f32(HOP);
        let height = hop(HOP.mul_f32(hops.fract()), HOP) * HOP_HEIGHT;
        let middle = way_after(hops);
        let half = f32::from(u16::try_from(HOPPER).unwrap()) / 2.;
        let at = (whole(middle - half), whole(ICONS - half - height));
        canvas.mark(at, HOPPER, true, true);
    }
    canvas
}

fn way_after(hops: f32) -> f32 {
    PROGRAM + (FOLDER - PROGRAM) * hops / f32::from(HOPS)
}

fn signs(canvas: &mut Canvas, moment: Duration) {
    let arrives = LEAVES + HOP * u32::from(HOPS);
    for landing in SIGNS {
        let landing_at = LEAVES + HOP * u32::from(landing);
        let is_passed = (landing_at..arrives + FADES_AFTER).contains(&moment);
        let ink = ThemeMode::Light.tokens().text.primary;
        let ink = if is_passed {
            ink
        } else {
            blend(ink, ground(), 0.2)
        };
        let left = whole(way_after(f32::from(landing))) - SIGN_PIXEL * 2;
        let top = whole(ICONS) - SIGN_PIXEL * 7 / 2;
        for (row, cells) in (0..).zip(SIGN) {
            for (column, _) in (0..).zip(cells.bytes()) {
                let at = (left + column * SIGN_PIXEL, top + row * SIGN_PIXEL);
                canvas.square(at, SIGN_PIXEL, bytes(ink));
            }
        }
    }
}

/// It moves by the rules of the pool in the installer, and is glad when the mark has arrived.
fn pool(canvas: &mut Canvas, moment: Duration) {
    // Everybody has long been there.
    const BEFORE: Duration = Duration::from_secs(60);

    let mut crowd = Crowd::new(MEMBERS.len());
    crowd.cheer(BEFORE + LEAVES + HOP * u32::from(HOPS));
    let now = BEFORE + moment;
    let beat = usize::try_from(moment.as_millis() / BEAT.as_millis()).unwrap();
    let idle = Idle::at(Idle::ROUND + beat, Mood::Calm);

    let places = Places::new(px(f32::from(BEAST)));
    let left = (i32::try_from(WIDTH).unwrap() - length(places.length(COLUMNS))) / 2;
    let place = |(column, row): (u8, u8), look: Look| {
        let step = length(places.step);
        let height = whole(f32::from(BEAST) * look.height);
        let (x, y) = (i32::from(column) * step, i32::from(row) * step);
        (left + x, POOL_TOP + y - height)
    };
    let side = length(places.mark());
    let margin = (length(places.length(MARK)) - side) / 2;
    let (x, y) = place(MARK_AT, crowd.mark(now));
    let side = u32::try_from(side).unwrap();
    let at = (x + margin, y + margin);
    canvas.mark(at, side, idle.mark_is_awake, idle.mark_looks_right);
    for (nth, member) in MEMBERS.iter().enumerate() {
        let at = place((member.column, member.row), crowd.look(nth, now));
        canvas.beast(at, member.picture, idle.blinks != Some(nth));
    }
}

/// How many pictures there are in a round.
fn count() -> u32 {
    let round = BEAT * u32::try_from(Idle::ROUND).unwrap();
    u32::try_from(round.as_millis() / FRAME.as_millis()).unwrap()
}

/// The part of the picture that differs: its left upper corner and its size.
fn changed(before: &Canvas, now: &Canvas) -> Option<[u32; 4]> {
    let row_length = (WIDTH * 3) as usize;
    let rows = before.0.chunks(row_length).zip(now.0.chunks(row_length));
    let mut edges: Option<[u32; 4]> = None;
    for (y, (before, now)) in (0..).zip(rows).filter(|(_, (before, now))| before != now) {
        let pixels = before.chunks(3).zip(now.chunks(3));
        for (x, _) in (0..).zip(pixels).filter(|(_, (before, now))| before != now) {
            let [left, top, right, _] = edges.unwrap_or([x, y, x, y]);
            edges = Some([left.min(x), top, right.max(x), y]);
        }
    }
    edges.map(|[left, top, right, bottom]| [left, top, right - left + 1, bottom - top + 1])
}

/// What is laid over the picture before.
#[derive(PartialEq)]
struct Layer {
    pixels: Vec<u8>,
    /// The left upper corner and the size.
    place: [u32; 4],
    /// In milliseconds.
    stays: u16,
}

fn film() -> Vec<Layer> {
    let frame = u16::try_from(FRAME.as_millis()).unwrap();
    let mut canvas = picture(FRAME * FIRST);
    let mut layers = vec![Layer {
        pixels: canvas.0.clone(),
        place: [0, 0, WIDTH, HEIGHT],
        stays: frame,
    }];
    for nth in 1..count() {
        let next = picture(FRAME * ((FIRST + nth) % count()));
        if let Some(place) = changed(&canvas, &next) {
            let [left, top, width, height] = place;
            let rows = (top..top + height).flat_map(|y| {
                let start = ((y * WIDTH + left) * 3) as usize;
                next.0[start..start + (width * 3) as usize].iter().copied()
            });
            layers.push(Layer {
                pixels: rows.collect(),
                place,
                stays: frame,
            });
            canvas = next;
        } else if let Some(last) = layers.last_mut() {
            last.stays += frame;
        }
    }
    layers
}

fn write(film: &[Layer]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::High);
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: DENSITY,
        yppu: DENSITY,
        unit: png::Unit::Meter,
    }));
    let count = u32::try_from(film.len()).unwrap();
    encoder.set_animated(count, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for layer in film {
        let [left, top, width, height] = layer.place;
        writer.reset_frame_position().unwrap();
        writer.set_frame_dimension(width, height).unwrap();
        writer.set_frame_position(left, top).unwrap();
        writer.set_frame_delay(layer.stays, 1000).unwrap();
        writer.write_image_data(&layer.pixels).unwrap();
    }
    writer.finish().unwrap();
    file
}

fn read(file: &[u8]) -> Vec<Layer> {
    let mut reader = png::Decoder::new(Cursor::new(file)).read_info().unwrap();
    let count = reader.info().animation_control().unwrap().num_frames;
    let next = |_| {
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let read = reader.next_frame(&mut pixels).unwrap();
        pixels.truncate(read.buffer_size());
        let frame = reader.info().frame_control().unwrap();
        Layer {
            pixels,
            place: [frame.x_offset, frame.y_offset, frame.width, frame.height],
            stays: frame.delay_num,
        }
    };
    (0..count).map(next).collect()
}

/// The same pictures may be packed into different bytes.
#[test]
fn the_picture_behind_the_disk_image_is_the_living_pool() {
    let path = "installer/macos/background.png";
    let film = film();
    let is_same = read(&file(path, || write(&film))) == film;
    assert!(is_same, "draw {path} anew");
}

#[test]
fn the_round_ends_as_it_begins() {
    let last = picture(FRAME * (count() - 1));
    assert_eq!(changed(&last, &picture(Duration::ZERO)), None);
}
