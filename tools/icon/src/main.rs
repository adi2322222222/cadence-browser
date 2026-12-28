//! Draws the icons of Hedgewren and Hedgewren Dev: a wren that sings in front of the
//! rising sun, printed in dots.
//!
//! `cargo run --release` writes them into `installer`, with the small picture in the setup program.
//! `cargo run --release -- FOLDER` writes a PNG of every size somewhere else, and a large one and an
//! SVG for websites and posts.

mod inks;
mod print;
mod wren;

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use inks::{DEV, HEDGEWREN, Inks};
use print::{Look, print};
use wren::{DISC, Shape, WIDE};

/// Red, green, blue and alpha of each pixel, from the upper left.
type Picture = Vec<[u8; 4]>;

/// The sizes that Windows shows in a title bar, on the taskbar, in lists and on the desktop, if a
/// screen has a scale of 100 to 200 %, so that it never has to shrink one. 256 is for everything
/// larger.
const SIZES: [usize; 18] =
    [16, 20, 24, 28, 30, 32, 36, 40, 42, 48, 56, 60, 64, 72, 80, 84, 96, 256];
/// How wide the picture in the setup program is.
const BMP: usize = 128;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).map(PathBuf::from);
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer");
    for (name, inks) in [("hedgewren", &HEDGEWREN), ("hedgewren-dev", &DEV)] {
        if let Some(folder) = &folder {
            fs::create_dir_all(folder)?;
            for size in SIZES.into_iter().chain([1024]) {
                let icon = draw(inks, size, dots(size))?;
                fs::write(folder.join(format!("{name}-{size}.png")), png(&icon, size)?)?;
            }
            fs::write(folder.join(format!("{name}.svg")), svg(&draw(inks, 128, 128)?, 128)?)?;
        } else {
            let mut icons = Vec::new();
            for size in SIZES {
                icons.push((size, draw(inks, size, dots(size))?));
            }
            fs::write(ours.join(format!("{name}.ico")), ico(&icons)?)?;
            fs::write(ours.join(format!("{name}.bmp")), bmp(&draw(inks, BMP, 64)?))?;
        }
    }
    Ok(())
}

/// How many dots wide an icon is. In the large one, a dot is as wide as in the window.
fn dots(size: usize) -> usize {
    if size < 128 { size } else { 128 }
}

/// The icon with every dot as a square of pixels.
fn draw(inks: &Inks, size: usize, dots: usize) -> Result<Picture, Box<dyn Error>> {
    let (picture, times) = (print(inks, &look(dots), dots)?, size / dots);
    let pixel = |index: usize| {
        let (x, y) = (index % size, index / size);
        let [red, green, blue] = picture[y / times * dots + x / times];
        // The large one is cut out along its dots. In a small one that would be a crooked circle.
        let alpha = if dots >= 128 {
            if disc(x / times, y / times, dots, 1) > 0.5 { 255 } else { 0 }
        } else {
            (disc(x, y, size, 16) * 255.0).round() as u8
        };
        if alpha == 0 { [0; 4] } else { [red, green, blue, alpha] }
    };
    Ok((0..size * size).map(pixel).collect())
}

/// How much of a square is in the round picture, from 0 to 1, if the whole one has `size` of them in
/// a row. It looks at `places` by `places` in it.
fn disc(x: usize, y: usize, size: usize, places: usize) -> f64 {
    let [middle_x, middle_y, radius] = DISC;
    let at = |square: usize, place: usize| {
        (square as f64 + (place as f64 + 0.5) / places as f64) * WIDE / size as f64
    };
    let is_in = |place: &usize| {
        let (x, y) = (at(x, place % places), at(y, place / places));
        (x - middle_x).hypot(y - middle_y) <= radius
    };
    (0..places * places).filter(is_in).count() as f64 / (places * places) as f64
}

/// The smaller the icon, the less is in it, and the larger that is.
fn look(dots: usize) -> Look {
    let (shape, eye, eye_dots, edge) = match dots {
        120.. => (Shape::Large, [165.0, 87.0], 5, 2.0),
        60.. => (Shape::Large, [165.0, 87.0], 2, 2.0),
        44.. => (Shape::Middle { has_wing: true }, [166.0, 90.0], 2, 2.0),
        38.. => (Shape::Middle { has_wing: false }, [166.0, 90.0], 2, 2.5),
        26.. => (Shape::Small, [160.0, 85.0], 2, 2.5),
        22.. => (Shape::Small, [160.0, 86.0], 2, 3.0),
        _ => (Shape::Tiny, [158.0, 90.0], 1, 3.5),
    };
    Look { shape, eye, eye_dots, edge }
}

/// The dots as squares, for programs that draw. Dots of one ink next to each other are one piece.
fn svg(picture: &[[u8; 4]], size: usize) -> Result<String, std::fmt::Error> {
    let mut text = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\">\n"
    );
    let mut inks: Vec<_> = picture.iter().filter(|dot| dot[3] > 0).collect();
    inks.sort_unstable();
    inks.dedup();
    for ink in inks {
        let [red, green, blue, _] = ink;
        write!(text, "<path fill=\"#{red:02X}{green:02X}{blue:02X}\" d=\"")?;
        for (y, line) in picture.chunks(size).enumerate() {
            let mut x = 0;
            for dots in line.chunk_by(|one, other| one == other) {
                if dots[0] == *ink {
                    write!(text, "M{x} {y}h{0}v1h-{0}z", dots.len())?;
                }
                x += dots.len();
            }
        }
        text.push_str("\"/>\n");
    }
    text.push_str("</svg>\n");
    Ok(text)
}

fn png(picture: &[[u8; 4]], size: usize) -> Result<Vec<u8>, png::EncodingError> {
    let mut data = Vec::new();
    let mut png = png::Encoder::new(&mut data, size as u32, size as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_compression(png::Compression::High);
    png.write_header()?.write_image_data(picture.as_flattened())?;
    Ok(data)
}

/// All sizes in one file of Windows.
fn ico(icons: &[(usize, Picture)]) -> Result<Vec<u8>, png::EncodingError> {
    let mut head = Vec::new();
    head.extend([0, 1, icons.len() as u16].map(u16::to_le_bytes).as_flattened());
    let mut body = Vec::new();
    for (size, icon) in icons {
        let place = 6 + 16 * icons.len() + body.len();
        let data = png(icon, *size)?;
        // 0 stands for 256.
        head.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        head.extend([data.len() as u32, place as u32].map(u32::to_le_bytes).as_flattened());
        body.extend(data);
    }
    head.extend(body);
    Ok(head)
}

/// The picture in the setup program, which is white behind it and shrinks it for most screens.
fn bmp(picture: &[[u8; 4]]) -> Vec<u8> {
    let (wide, length) = (BMP as u32, (BMP * BMP * 3) as u32);
    let mut data = b"BM".to_vec();
    data.extend([54 + length, 0, 54, 40, wide, wide].map(u32::to_le_bytes).as_flattened());
    data.extend([1_u16, 24].map(u16::to_le_bytes).as_flattened());
    data.extend([0, length, 0, 0, 0, 0].map(u32::to_le_bytes).as_flattened());
    // The lowest row comes first.
    for line in picture.chunks(BMP).rev() {
        for [r, g, b, alpha] in line {
            let on_white = |part: u8| {
                let (part, alpha) = (u32::from(part), u32::from(*alpha));
                ((part * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            };
            data.extend([*b, *g, *r].map(on_white));
        }
    }
    data
}
