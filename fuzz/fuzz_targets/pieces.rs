//! A film that a website hands over in pieces.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| hedgewren_media::fuzz::read_pieces(data));
