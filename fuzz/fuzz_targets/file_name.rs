//! A website can only choose a name for a file, and nothing else with it.
#![no_main]

use hedgewren_core::{Url, file_name, is_attachment};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: (&str, &str, &str, &str)| {
    let (header, page, path, kind) = input;
    is_attachment(header);
    let Ok(address) = Url::parse(&format!("https://example.com/{path}")) else { return };
    let name = file_name(&address, some(header), some(page), some(kind));
    assert!(!name.is_empty() && name.len() <= 255, "{name:?}");
    let is_bad = |letter: char| letter.is_control() || "/\\<>:\"|?*\u{202E}".contains(letter);
    assert!(!name.contains(is_bad), "{name:?}");
    // Windows drops these at the end, and a name with only dots is a folder.
    assert!(!name.ends_with(['.', ' ']) && !name.starts_with(['.', ' ']), "{name:?}");
    let device = name.split('.').next().unwrap().trim_end().to_ascii_lowercase();
    assert!(!["con", "prn", "aux", "nul", "com1", "lpt1"].contains(&device.as_str()), "{name:?}");
});

fn some(text: &str) -> Option<&str> {
    Some(text).filter(|text| !text.is_empty())
}
