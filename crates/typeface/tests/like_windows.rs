//! Compares our numbers with DirectWrite's, for every font that comes with Windows.
#![cfg(windows)]

use std::fs;
use std::sync::Arc;

use cadence_typeface::{Measures, advance, bold_extra, bounds, glyph};
use dwrote::{DWRITE_FONT_SIMULATIONS_BOLD, DWRITE_FONT_SIMULATIONS_NONE, FontFace, FontFile};
use skrifa::font::{Blob, Font};

const CHARACTERS: &str = "Aaxg0 ,€éßЖאع水😀\u{ad}\u{a0}";

/// The numbers of one glyph: its width, then its ink.
type Glyph = [f32; 5];

fn ours(font: &Font, id: u32, is_bold: bool) -> Glyph {
    let extra = if is_bold { bold_extra(font) } else { 0. };
    let [left, bottom, width, height] = bounds(font, id).unwrap_or_default();
    [advance(font, id).unwrap() + extra, left, bottom, width + extra, height + extra]
}

fn theirs(face: &FontFace, id: u32) -> Glyph {
    let glyph = face.design_glyph_metrics(&[id as u16], false).unwrap()[0];
    let (width, height) = (glyph.advanceWidth as i32, glyph.advanceHeight as i32);
    [
        width,
        glyph.leftSideBearing,
        glyph.verticalOriginY + glyph.bottomSideBearing - height,
        width - glyph.leftSideBearing - glyph.rightSideBearing,
        height - glyph.topSideBearing - glyph.bottomSideBearing,
    ]
    .map(|value| value as f32)
}

/// Compares one font. Returns how many glyphs were compared and which ones differ.
fn compare(font: &Font, face: &FontFace, name: &str, is_bold: bool) -> (u32, Vec<String>) {
    let measures = face.metrics().metrics0();
    let measures = Measures {
        units_per_em: measures.designUnitsPerEm.into(),
        ascent: measures.ascent.into(),
        descent: measures.descent.into(),
        line_gap: measures.lineGap.into(),
        x_height: measures.xHeight.into(),
        underline_position: measures.underlinePosition.into(),
        underline_thickness: measures.underlineThickness.into(),
        strikethrough_position: measures.strikethroughPosition.into(),
        strikethrough_thickness: measures.strikethroughThickness.into(),
    };
    let mut different = Vec::new();
    if Measures::of(font) != measures {
        different.push(format!("{:?} but {measures:?}", Measures::of(font)));
    }
    for character in CHARACTERS.chars() {
        let theirs = face.glyph_indices(&[character.into()]).unwrap()[0];
        let ours = glyph(font, character).unwrap_or(0);
        if ours != theirs.into() {
            different.push(format!("{character:?} is glyph {ours} but {theirs}"));
        }
    }
    let glyphs = (0..face.get_glyph_count().into()).step_by(7);
    let mut count = 0;
    for id in glyphs {
        let (ours, theirs) = (ours(font, id, is_bold), theirs(face, id));
        count += 1;
        // Windows rounds the corners of a glyph differently.
        if ours.iter().zip(theirs).any(|(ours, theirs)| (ours - theirs).abs() > 1.) {
            different.push(format!("glyph {id} is {ours:?} but {theirs:?}"));
        }
    }
    println!("{name}: {} of {count} differ", different.len());
    (count, different)
}

fn check(is_bold: bool) {
    let simulations =
        if is_bold { DWRITE_FONT_SIMULATIONS_BOLD } else { DWRITE_FONT_SIMULATIONS_NONE };
    let folder = fs::read_dir("C:\\Windows\\Fonts").unwrap();
    let mut paths: Vec<_> = folder.map(|file| file.unwrap().path()).collect();
    paths.sort();
    let mut fonts = 0;
    for path in paths {
        let name = path.file_name().unwrap().display().to_string();
        let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
        if !["ttf", "ttc", "otf"].iter().any(|known| ending == *known) {
            continue;
        }
        let Some(file) = FontFile::new_from_path(&path) else { continue };
        let data = Arc::new(fs::read(&path).unwrap());
        for index in 0.. {
            let Ok(face) = file.create_face(index, simulations) else { break };
            let font = Font::new(Blob::Shared(data.clone()), index).expect(&name);
            let (count, different) = compare(&font, &face, &format!("{name} {index}"), is_bold);
            for line in different.iter().take(5) {
                println!("  {line}");
            }
            fonts += 1;
            assert!(different.len() as u32 <= 1 + count / 50, "{name}");
        }
    }
    assert!(fonts > 50, "only {fonts} fonts");
}

#[test]
fn every_font_measures_the_same() {
    check(false);
    println!("now in bold");
    check(true);
}
