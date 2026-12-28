//! Fonts from websites. What comes out has to go in again.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|font: &[u8]| {
    if let Some(clean) = hedgewren_gate::clean_font(font) {
        assert!(hedgewren_gate::clean_font(&clean).is_some());
    }
});
