//! Looks at the fonts of this Windows, which is Windows 10 or 11 on the test computers of GitHub.
#![cfg(windows)]

use dwrote::FontCollection;
use hedgewren_typeface::{glyph, is_everywhere};
use skrifa::font::{Blob, Font};

#[test]
fn this_windows_has_what_every_windows_has() {
    let fonts = FontCollection::system();
    let families: Vec<_> =
        fonts.families_iter().filter_map(|family| family.family_name().ok()).collect();
    let (shown, hidden): (Vec<_>, Vec<_>) =
        families.iter().partition(|family| is_everywhere(family));
    println!("websites find {shown:?}\nand not {hidden:?}");
    // These are the ones that pages name most, and the ones that Servo takes by itself.
    for family in [
        "Arial",
        "Calibri",
        "Cambria",
        "Comic Sans MS",
        "Consolas",
        "Courier New",
        "Ebrima",
        "Gadugi",
        "Georgia",
        "Impact",
        "Leelawadee UI",
        "Malgun Gothic",
        "Microsoft YaHei",
        "Nirmala UI",
        "Segoe UI",
        "Segoe UI Emoji",
        "Segoe UI Historic",
        "Segoe UI Symbol",
        "Tahoma",
        "Times New Roman",
        "Trebuchet MS",
        "Verdana",
        "Yu Gothic",
    ] {
        assert!(shown.iter().any(|shown| *shown == family), "{family} is missing");
    }
}

/// The fonts that engine patch 17 names for these scripts. The ones that Servo names are not on every
/// Windows.
#[test]
fn rare_scripts_have_a_font() {
    for (file, letter) in [
        ("ebrima.ttf", 'ሀ'),
        ("gadugi.ttf", 'Ꭰ'),
        ("gadugi.ttf", 'ᐁ'),
        ("LeelawUI.ttf", 'ກ'),
        ("seguihis.ttf", 'ܐ'),
    ] {
        let bytes = std::fs::read(format!("C:\\Windows\\Fonts\\{file}")).unwrap();
        let font = Font::new(Blob::from(bytes), 0).unwrap();
        assert!(glyph(&font, letter).is_some(), "{file} has no {letter}");
    }
}
