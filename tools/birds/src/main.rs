//! Draws the birds on the start page.
//!
//! `cargo run --release` writes a file for each bird into `crates/shell/pictures/birds`. A file has
//! all pictures of the bird, eight in a row. `cargo run --release -- FOLDER 4` writes them somewhere
//! else, with four times as many dots.

mod bird;
mod math;
mod paint;
mod poses;
mod print;

use std::error::Error;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use bird::{Bird, Kind};
use print::{PALETTE, Sheet, print};

/// The size of a picture in the window, in dots, and where the bird stands in it.
const SIZE: (usize, usize) = (120, 128);
const PLACE: (usize, usize) = (60, 88);
const COLUMNS: usize = 8;
/// How large a dot is there.
const DOT: f64 = 0.0256;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/shell/pictures/birds");
    let folder = args.next().map_or(ours, PathBuf::from);
    let finer = args.next().map_or(Ok(1), |number| number.parse())?;
    fs::create_dir_all(&folder)?;
    for (kind, name) in [(Kind::Bluebird, "bluebird"), (Kind::BlueTit, "blue-tit")] {
        let poses = poses::all(kind);
        let (width, height) = (SIZE.0 * finer, SIZE.1 * finer);
        let dot = DOT / finer as f64;
        let (left, top) = (PLACE.0 as f64 * -DOT, PLACE.1 as f64 * DOT);
        let sheet = Sheet { width, height, left, top, dot, rays: 3 };
        let rows = poses.len().div_ceil(COLUMNS);
        let mut all = vec![0; width * COLUMNS * height * rows];
        for (number, pose) in poses.into_iter().enumerate() {
            let inks = print(&Bird::new(pose), &sheet);
            let is_cut = |place: usize| {
                let (x, y) = (place % width, place / width);
                x == 0 || y == 0 || x == width - 1 || y == height - 1
            };
            if inks.iter().enumerate().any(|(place, ink)| *ink > 0 && is_cut(place)) {
                eprintln!("{name}: picture {number} doesn't fit");
            }
            let corner = number / COLUMNS * height * width * COLUMNS + number % COLUMNS * width;
            for (row, inks) in inks.chunks(width).enumerate() {
                all[corner + row * width * COLUMNS..][..width].copy_from_slice(inks);
            }
        }
        let file = File::create(folder.join(format!("{name}.png")))?;
        let size = [width * COLUMNS, height * rows].map(|length| length as u32);
        let mut png = png::Encoder::new(file, size[0], size[1]);
        png.set_color(png::ColorType::Indexed);
        png.set_compression(png::Compression::High);
        png.set_palette(PALETTE.as_flattened());
        png.set_trns(vec![0]);
        png.write_header()?.write_image_data(&all)?;
    }
    Ok(())
}
