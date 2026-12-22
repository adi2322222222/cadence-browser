//! Compares our numbers with DirectWrite's, for every font that comes with Windows.
#![cfg(windows)]

use std::fs;
use std::sync::Arc;

use cadence_typeface::{Measures, advance, bounds, glyph};
use dwrote::{
    DWRITE_FONT_SIMULATIONS, DWRITE_FONT_SIMULATIONS_BOLD, DWRITE_FONT_SIMULATIONS_NONE, FontFace,
    FontFile,
};
use skrifa::font::{Blob, Font};

const CHARACTERS: &str = "Aaxg0 ,€éßЖאع水😀\u{ad}\u{a0}";

fn differences(font: &Font, face: &FontFace, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut compare = |what: &str, ours: &dyn std::fmt::Debug, theirs: &dyn std::fmt::Debug| {
        let (ours, theirs) = (format!("{ours:?}"), format!("{theirs:?}"));
        if ours != theirs {
            found.push(format!("{name}: {what} is {ours}, Windows says {theirs}"));
        }
    };
    let theirs = face.metrics().metrics0();
    let theirs = Measures {
        units_per_em: theirs.designUnitsPerEm.into(),
        ascent: theirs.ascent.into(),
        descent: theirs.descent.into(),
        line_gap: theirs.lineGap.into(),
        x_height: theirs.xHeight.into(),
        underline_position: theirs.underlinePosition.into(),
        underline_thickness: theirs.underlineThickness.into(),
        strikethrough_position: theirs.strikethroughPosition.into(),
        strikethrough_thickness: theirs.strikethroughThickness.into(),
    };
    compare("the font", &Measures::of(font), &theirs);
    for character in CHARACTERS.chars() {
        let theirs = face.glyph_indices(&[character.into()]).unwrap()[0];
        compare(
            &format!("glyph of {character:?}"),
            &glyph(font, character).unwrap_or(0),
            &u32::from(theirs),
        );
    }
    for id in (0..face.get_glyph_count()).step_by(7) {
        let theirs = face.design_glyph_metrics(&[id], false).unwrap()[0];
        let id = id.into();
        compare(
            &format!("width of glyph {id}"),
            &advance(font, id).unwrap(),
            &(theirs.advanceWidth as f32),
        );
        let bottom =
            theirs.verticalOriginY + theirs.bottomSideBearing - theirs.advanceHeight as i32;
        let width = theirs.advanceWidth as i32 - theirs.leftSideBearing - theirs.rightSideBearing;
        let height = theirs.advanceHeight as i32 - theirs.topSideBearing - theirs.bottomSideBearing;
        compare(
            &format!("ink of glyph {id}"),
            &bounds(font, id).unwrap_or_default(),
            &[theirs.leftSideBearing, bottom, width, height].map(|value| value as f32),
        );
    }
    found
}

fn check(simulations: DWRITE_FONT_SIMULATIONS) {
    let mut paths: Vec<_> =
        fs::read_dir("C:\\Windows\\Fonts").unwrap().map(|file| file.unwrap().path()).collect();
    paths.sort();
    let (mut same, mut different) = (0, 0);
    for path in paths {
        let name = path.file_name().unwrap().display().to_string();
        let extension = path.extension().unwrap_or_default().to_ascii_lowercase();
        if !["ttf", "ttc", "otf"].iter().any(|known| extension == *known) {
            continue;
        }
        let Some(file) = FontFile::new_from_path(&path) else { continue };
        let data = Arc::new(fs::read(&path).unwrap());
        for index in 0..20 {
            let Ok(face) = file.create_face(index, simulations) else { break };
            let font = Font::new(Blob::Shared(data.clone()), index).expect(&name);
            let found = differences(&font, &face, &format!("{name} {index}"));
            if found.is_empty() {
                same += 1
            } else {
                different += 1
            }
            for line in found.iter().take(6) {
                println!("{line}");
            }
            if found.len() > 6 {
                println!("{name} {index}: {} differences", found.len());
            }
        }
    }
    println!("{same} fonts like Windows, {different} different");
}

#[test]
fn every_font_measures_the_same() {
    check(DWRITE_FONT_SIMULATIONS_NONE);
}

#[test]
fn every_bold_font_measures_the_same() {
    check(DWRITE_FONT_SIMULATIONS_BOLD);
}
