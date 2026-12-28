//! Draws the icons of Hedgewren and Hedgewren Dev: a round wren with its tail up, printed in dots.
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
use print::{Look, Picture, print};
use wren::Shape;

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
    let pixel = |index: usize| picture[index / size / times * dots + index % size / times];
    Ok((0..size * size).map(pixel).collect())
}

/// In a small icon, the eye, the stripe over it, the beak and the tail are larger, or they would be
/// gone.
fn look(dots: usize) -> Look {
    let part = dots as f64 / wren::WIDE;
    let large = Look {
        shape: Shape { has_wide_tail: false, stripe: [0.0, 0.0], beak: 0.0 },
        eye: [358.0, 217.0, 54.0 * part],
        light: Some([1.0, 2.0]),
        has_line: true,
        edge: 1.3,
    };
    let small = |stripe, beak, eye, light, edge| Look {
        shape: Shape { has_wide_tail: true, stripe, beak },
        eye,
        light,
        has_line: false,
        edge,
    };
    match dots {
        120.. => Look { light: Some([2.0, 4.0]), ..large },
        60.. => large,
        44.. => Look {
            shape: Shape { stripe: [0.0, 4.0], ..large.shape },
            eye: [356.0, 218.0, 60.0 * part],
            ..large
        },
        34.. => small([0.0, 6.0], 4.0, [354.0, 220.0, 66.0 * part], Some([1.0, 1.0]), 1.3),
        28.. => small([0.0, 10.0], 8.0, [352.0, 222.0, 4.0], Some([0.5, 1.0]), 1.8),
        22.. => small([0.0, 12.0], 22.0, [350.0, 224.0, 3.0], None, 2.5),
        18.. => small([4.0, 10.0], 16.0, [352.0, 224.0, 3.0], None, 3.0),
        _ => small([8.0, 12.0], 20.0, [352.0, 226.0, 2.0], None, 4.0),
    }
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
