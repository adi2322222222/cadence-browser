//! What a hacked page process asks the network for. See `crates/gate/src/fuzz.rs`.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(init: hedgewren_gate::fuzz::write_first("network"), |bytes: &[u8]| {
    hedgewren_gate::fuzz::network(bytes)
});
