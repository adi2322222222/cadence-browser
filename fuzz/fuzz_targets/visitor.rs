//! Whoever finds the address of the front desk gets nothing out of it, and gives the browser nothing
//! but single lines.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| hedgewren_frontdesk::read_anything(bytes));
