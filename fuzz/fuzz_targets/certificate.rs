//! Certificates of websites. A changed one is in no public log.
#![no_main]

use std::sync::LazyLock;

use hedgewren_transparency::{Logs, Secret};
use libfuzzer_sys::fuzz_target;

/// The day when the first inputs were in the logs.
const NOW: u64 = 1_798_400_106;

static LOGS: LazyLock<Logs> = LazyLock::new(|| {
    Logs::read(include_str!("../../crates/transparency/log_list.json")).expect("a test reads it")
});

fuzz_target!(|certificate: &[u8]| {
    // The receipts of the first inputs are for another authority, so none of them counts.
    match LOGS.check(certificate, b"an authority", NOW) {
        Err(Secret::TooFew { logs, .. }) => assert_eq!(logs, 0),
        Err(Secret::Unreadable) => {}
        other => panic!("{other:?}"),
    }
});
