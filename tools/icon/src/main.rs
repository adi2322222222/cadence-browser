//! Draws the icons of Hedgewren and Hedgewren Dev: a wren that looks out of its hedge.
//!
//! `cargo run --release` writes them into `installer`, with the small picture in the setup program.
//! `cargo run --release -- FOLDER` writes a PNG of every size somewhere else, and a large one for
//! websites and posts.

mod inks;
#[path = "../../birds/src/math.rs"]
#[expect(dead_code, reason = "the other birds need more of it")]
mod math;
mod print;
mod wren;

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use print::{Picture, in_dots, smooth};
use wren::{Look, Wren};

/// The sizes that Windows shows in a title bar, on the taskbar, in lists and on the desktop, if a
/// screen has a scale of 100 to 200 %, so that it never has to shrink one. 256 is for everything
/// larger.
const SIZES: [usize; 18] =
    [16, 20, 24, 28, 30, 32, 36, 40, 42, 48, 56, 60, 64, 72, 80, 84, 96, 256];
/// From here on, an icon has dots. Smaller ones are smooth.
const DOTS_FROM: usize = 64;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).map(PathBuf::from);
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer");
    for (name, row) in [("hedgewren", &inks::MOSS), ("hedgewren-dev", &inks::ROSEHIP)] {
        let icons = SIZES.map(|size| (size, draw(row, size)));
        if let Some(folder) = &folder {
            fs::create_dir_all(folder)?;
            for (size, icon) in &icons {
                fs::write(folder.join(format!("{name}-{size}.png")), png(icon, *size)?)?;
            }
            let large = larger(&in_dots(&Wren::new(look(256)), row, 128), 128, 8);
            fs::write(folder.join(format!("{name}-1024.png")), png(&large, 1024)?)?;
        } else {
            fs::write(ours.join(format!("{name}.ico")), ico(&icons)?)?;
            fs::write(ours.join(format!("{name}.bmp")), bmp(row))?;
        }
    }
    Ok(())
}

fn draw(row: &[u32; 5], size: usize) -> Picture {
    let wren = Wren::new(look(size));
    match size {
        DOTS_FROM.. => larger(&in_dots(&wren, row, dots(size)), dots(size), size / dots(size)),
        _ => smooth(&wren, row, size),
    }
}

/// How many dots or pixels wide an icon is. In the large one, a dot is as wide as in the window.
fn dots(size: usize) -> usize {
    if size < 128 { size } else { size / 2 }
}

fn look(size: usize) -> Look {
    let dot = 2.0 / dots(size) as f64;
    // How wide the eye is and where the light in it is and how wide, in dots. The other numbers are
    // the same in every size: the smaller the icon, the stronger its brow and its beak.
    let (eye, light, brow, beak) = match size {
        128.. => (14.6, Some([2.0, 2.0, 5.0]), [0.034, 0.030], 0.068),
        90.. => (11.0, Some([2.0, 2.0, 3.2]), [0.034, 0.030], 0.068),
        76.. => (9.0, Some([1.5, 1.5, 1.8]), [0.034, 0.030], 0.070),
        64.. => (8.0, Some([1.0, 1.0, 1.8]), [0.036, 0.030], 0.072),
        56.. => (7.2, Some([1.0, 1.0, 2.2]), [0.036, 0.028], 0.074),
        44.. => (6.0, Some([1.0, 1.0, 1.9]), [0.038, 0.026], 0.078),
        34.. => (5.0, Some([1.0, 1.0, 1.1]), [0.040, 0.024], 0.082),
        28.. => (4.4, Some([0.5, 0.5, 1.1]), [0.042, 0.022], 0.086),
        22.. => (3.4, None, [0.046, 0.018], 0.096),
        18.. => (3.0, None, [0.048, 0.016], 0.104),
        _ => (2.4, None, [0.056, 0.014], 0.110),
    };
    // The smallest one has no room for a margin of half a pixel.
    let (large, x) = if size < 18 { (1.24, 0.12) } else { (1.28, 0.065) };
    let part = dot / large;
    let mut look = Look {
        size: large,
        x,
        y: -0.17,
        eye: eye / 2.0 * part,
        light: light.map(|[x, y, wide]| [x * part, y * part, wide / 2.0 * part]),
        brow,
        beak: [0.27, beak],
        tail: if size < 28 { 0.150 } else { 0.140 },
        has_bars: size >= DOTS_FROM,
        has_feathers: size >= 128,
    };
    // The eye sits right on the pixels, or it would be a crooked spot. If it is an odd number of
    // them wide, its middle is in the middle of one.
    let odd = if eye.round() as usize % 2 == 1 { 0.5 } else { 0.0 };
    let (x, y) = Wren::new(look).eye();
    let to_dots = |place: f64| ((place / dot - odd).round() + odd) * dot - place;
    look.x += to_dots(x);
    look.y += to_dots(y);
    look
}

/// Every pixel as a square of `times` by `times`.
fn larger(picture: &Picture, size: usize, times: usize) -> Picture {
    let wide = size * times;
    let pixels = 0..wide * wide;
    pixels.map(|index| picture[index / wide / times * size + index % wide / times]).collect()
}

fn png(picture: &Picture, size: usize) -> Result<Vec<u8>, png::EncodingError> {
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
        let place = head_size(icons.len()) + body.len();
        let data = png(icon, *size)?;
        // 0 stands for 256.
        head.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        head.extend([data.len() as u32, place as u32].map(u32::to_le_bytes).as_flattened());
        body.extend(data);
    }
    head.extend(body);
    Ok(head)
}

fn head_size(count: usize) -> usize {
    6 + 16 * count
}

/// The picture in the setup program, which is white behind it and shrinks it for most screens.
fn bmp(row: &[u32; 5]) -> Vec<u8> {
    const SIZE: usize = 128;
    let picture = smooth(&Wren::new(Look { has_bars: true, ..look(48) }), row, SIZE);
    let length = SIZE * SIZE * 3;
    let mut data = b"BM".to_vec();
    data.extend(
        [54 + length as u32, 0, 54, 40, SIZE as u32, SIZE as u32]
            .map(u32::to_le_bytes)
            .as_flattened(),
    );
    data.extend([1_u16, 24].map(u16::to_le_bytes).as_flattened());
    data.extend([0, length as u32, 0, 0, 0, 0].map(u32::to_le_bytes).as_flattened());
    // The lowest row comes first.
    for line in picture.chunks(SIZE).rev() {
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
