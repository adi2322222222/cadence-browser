//! Pages that the browser reads without the engine. This happens outside the container of a page.
#![no_main]

use hedgewren_core::Url;
use hedgewren_reader::{Document, Robots, plain_text};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|file: &[u8]| {
    let address = Url::parse("https://www.example.com/list?page=1").unwrap();
    let page = Document::read(file, None, &address);
    page.title();
    page.text();
    page.tables();
    page.needs_engine();
    page.has_scripts();
    for link in page.links() {
        assert!(matches!(link.address.scheme(), "http" | "https"), "{}", link.address);
    }
    if let Some(list) = page.lists().first() {
        page.rest_of(list);
    }
    Robots::read(&plain_text(file, None));
});
