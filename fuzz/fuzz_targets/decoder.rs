//! Films and sound from websites, unpacked.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| hedgewren_media::fuzz::unpack(data));
