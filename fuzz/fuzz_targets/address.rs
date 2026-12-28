//! What someone types into the search bar never leads to anything but the web.
#![no_main]

use hedgewren_core::{Search, is_onion, parse_address};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let Ok(url) = parse_address(text, Search::default()) else { return };
    match url.scheme() {
        "https" => {}
        // Someone can write it out. The network then asks for https anyway.
        "http" if is_written_out(text) => {}
        "http" => {
            let host = url.host_str().unwrap();
            let is_here = host == "localhost" || host.starts_with("127.") || host == "[::1]";
            assert!(is_here || is_onion(host), "{url}");
        }
        "about" => assert_eq!(url.path(), "blank"),
        other => panic!("{other}: {text:?}"),
    }
});

fn is_written_out(text: &str) -> bool {
    let text: String = text.chars().filter(|letter| !letter.is_control()).collect();
    text.trim().to_ascii_lowercase().starts_with("http:")
}
