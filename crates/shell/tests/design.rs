//! Checks that the window keeps to `docs/DESIGN.md`: only a few files decide what colours, letters
//! and corners there are, and everything else uses theirs.

use std::fs;
use std::path::{Path, PathBuf};

/// What nobody may write, and the files that decide it.
const RULES: &[(&str, &[&str], &str)] = &[
    (
        "Color32::from_",
        &["birds.rs", "inks.rs", "icon.rs", "scenery.rs"],
        "take a colour from `look.rs`",
    ),
    ("Color32::BLACK", &["inks.rs"], "take a colour from `look.rs`"),
    ("Color32::GRAY", &[], "take a colour from `look.rs`"),
    ("Color32::RED", &[], "take a colour from `look.rs`"),
    ("FontId::", &["look.rs"], "use `small`, `row`, `body` or `title` of `look.rs`"),
    ("FontFamily::", &["look.rs"], "use `small`, `row`, `body` or `title` of `look.rs`"),
    ("Shadow {", &["look.rs"], "nothing has a shadow"),
    ("egui::Slider", &[], "use a part of `parts.rs`"),
    (".checkbox(", &[], "use `check` of `parts.rs`"),
    (".radio", &[], "use `option` or `segments` of `parts.rs`"),
    (".spinner(", &[], "nothing moves by itself"),
    ("animate_", &[], "`motion.rs` lets everything move"),
    ("set_opacity(", &[], "nothing is see-through"),
];

#[test]
fn only_a_few_files_decide_how_things_look() {
    let mut problems = Vec::new();
    for path in files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        // Git may give the lines other ends on Windows.
        let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        // Tests can use what they want.
        let code = text.split("\n#[cfg(test)]\nmod tests").next().unwrap();
        for (line, code) in code.lines().enumerate() {
            let line = line + 1;
            for (what, files, instead) in RULES {
                if code.contains(what) && !files.contains(&name.as_str()) {
                    problems.push(format!("{name}:{line} has `{what}`: {instead}"));
                }
            }
            for (call, instead) in [
                ("corner_radius(", "use a corner of `look.rs`"),
                ("rect_filled(", "use a corner of `look.rs`"),
                (".size(", "use `small`, `row`, `body` or `title` of `look.rs`"),
            ] {
                if number(code, call).is_some_and(|number| number != 0.0) {
                    problems.push(format!("{name}:{line}: {instead}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "docs/DESIGN.md says why:\n{}", problems.join("\n"));
}

/// All files in a folder and in the ones inside it.
fn files(folder: &Path) -> Vec<PathBuf> {
    let inside = fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
    inside.flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

/// The size in a call, if it is a number and not a name. For a rectangle, it comes second.
fn number(code: &str, call: &str) -> Option<f32> {
    let inside = code.split_once(call)?.1;
    let inside = if call == "rect_filled(" { inside.split_once(", ")?.1 } else { inside };
    inside.split([',', ')']).next()?.parse().ok()
}

#[test]
fn a_size_that_is_a_number_is_found() {
    assert_eq!(number("frame.corner_radius(6)", "corner_radius("), Some(6.0));
    assert_eq!(number("paint.rect_filled(place, 5.0, ink())", "rect_filled("), Some(5.0));
    assert_eq!(number("paint.rect_filled(place, CARD, ink())", "rect_filled("), None);
    assert_eq!(number("RichText::new(name).size(15.0)", ".size("), Some(15.0));
    assert_eq!(number("text.size().x + 14.0", ".size("), None);
}
