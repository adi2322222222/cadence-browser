//! Answers about names from a service that lies.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|message: &[u8]| {
    let _ = hedgewren_gate::dns::answer(message, "www.example.com");
});
