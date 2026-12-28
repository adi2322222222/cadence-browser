//! Draws the icons of Hedgewren and Hedgewren Dev: a wren with its tail up.
//!
//! `cargo run --release` writes them into `installer`, with the small picture in the setup program.
//! `cargo run --release -- FOLDER` writes a PNG of every size somewhere else, a large one for
//! websites and posts, and an SVG.

mod wren;

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};
use wren::{DEV, HEDGEWREN, Inks, Look};

/// Red, green, blue and alpha of each pixel, from the upper left.
type Picture = Vec<[u8; 4]>;

/// The sizes that Windows shows in a title bar, on the taskbar, in lists and on the desktop, if a
/// screen has a scale of 100 to 200 %, so that it never has to shrink one. 256 is for everything
/// larger.
const SIZES: [u32; 18] = [16, 20, 24, 28, 30, 32, 36, 40, 42, 48, 56, 60, 64, 72, 80, 84, 96, 256];

/// How wide the picture in the setup program is.
const BMP: u32 = 128;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).map(PathBuf::from);
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer");
    for (name, inks) in [("hedgewren", &HEDGEWREN), ("hedgewren-dev", &DEV)] {
        if let Some(folder) = &folder {
            fs::create_dir_all(folder)?;
            for size in SIZES.into_iter().chain([1024]) {
                let icon = draw(inks, &look(size), size)?;
                fs::write(folder.join(format!("{name}-{size}.png")), png(&icon, size)?)?;
            }
            fs::write(folder.join(format!("{name}.svg")), wren::drawing(inks, &look(1024)))?;
        } else {
            let mut icons = Vec::new();
            for size in SIZES {
                icons.push((size, draw(inks, &look(size), size)?));
            }
            fs::write(ours.join(format!("{name}.ico")), ico(&icons)?)?;
            fs::write(ours.join(format!("{name}.bmp")), bmp(&draw(inks, &look(48), BMP)?))?;
        }
    }
    Ok(())
}

/// In a small icon, the eye, the stripe over it and the beak are larger, or they would be gone.
fn look(size: u32) -> Look {
    let pixel = 512.0 / f64::from(size);
    // How many pixels wide the eye is. Then, in parts of the bird, the stripe and the beak.
    let (eye, brow, beak) = match size {
        44.. => (54.0 / pixel, [0.0, 0.0], 0.0),
        34.. => (4.6, [2.0, 4.0], 2.0),
        28.. => (4.0, [4.0, 6.0], 4.0),
        22.. => (3.2, [6.0, 8.0], 8.0),
        18.. => (3.0, [8.0, 6.0], 12.0),
        _ => (2.4, [10.0, 4.0], 16.0),
    };
    // The eye of a small icon sits right on the pixels, or it would be a crooked spot. If it is an
    // odd number of them wide, its middle is in the middle of one.
    let odd = if eye.round() as u32 % 2 == 1 { 0.5 } else { 0.0 };
    let place = |at: f64| if size < 64 { ((at / pixel - odd).round() + odd) * pixel } else { at };
    Look { eye: [place(358.0), place(217.0), eye / 2.0 * pixel], has_light: size >= 28, brow, beak }
}

/// Draws the icon eight times as large and shrinks it, so that all edges are smooth.
fn draw(inks: &Inks, look: &Look, size: u32) -> Result<Picture, Box<dyn Error>> {
    const TIMES: u32 = 8;
    let tree = Tree::from_str(&wren::drawing(inks, look), &Options::default())?;
    let mut large = Pixmap::new(size * TIMES, size * TIMES).ok_or("no such size")?;
    let scale = (size * TIMES) as f32 / 512.0;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut large.as_mut());
    let pixel = |index: u32| {
        let (left, top) = (index % size * TIMES, index / size * TIMES);
        let mut sum = [0; 4];
        for part in 0..TIMES * TIMES {
            // The colours are already multiplied by the alpha.
            let from = large.pixel(left + part % TIMES, top + part / TIMES).expect("inside");
            let from = [from.red(), from.green(), from.blue(), from.alpha()];
            sum.iter_mut().zip(from).for_each(|(sum, part)| *sum += u32::from(part));
        }
        let [colours @ .., alpha] = sum;
        let [red, green, blue] = colours.map(|part| match alpha {
            0 => 0,
            _ => ((part * 255 + alpha / 2) / alpha) as u8,
        });
        [red, green, blue, ((alpha + TIMES * TIMES / 2) / (TIMES * TIMES)) as u8]
    };
    Ok((0..size * size).map(pixel).collect())
}

fn png(picture: &[[u8; 4]], size: u32) -> Result<Vec<u8>, png::EncodingError> {
    let mut data = Vec::new();
    let mut png = png::Encoder::new(&mut data, size, size);
    png.set_color(png::ColorType::Rgba);
    png.set_compression(png::Compression::High);
    png.write_header()?.write_image_data(picture.as_flattened())?;
    Ok(data)
}

/// All sizes in one file of Windows.
fn ico(icons: &[(u32, Picture)]) -> Result<Vec<u8>, png::EncodingError> {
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
    let length = BMP * BMP * 3;
    let mut data = b"BM".to_vec();
    data.extend([54 + length, 0, 54, 40, BMP, BMP].map(u32::to_le_bytes).as_flattened());
    data.extend([1_u16, 24].map(u16::to_le_bytes).as_flattened());
    data.extend([0, length, 0, 0, 0, 0].map(u32::to_le_bytes).as_flattened());
    // The lowest row comes first.
    for line in picture.chunks(BMP as usize).rev() {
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
