//! Remote agents: an AI program from somewhere else uses the open window, and gets clean pages only,
//! unless the person chose real tabs for it. `real_tabs.rs` is about those.
//!
//! The front desk has tests of its own in `crates/frontdesk`. As in `agent.rs`, nothing is tested
//! without a screen.

mod common;

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use common::afar::{Afar, PATIENCE, choose, tab};
use common::agent::{Agent, allow};
use common::{Site, page, path};
use serde_json::json;

/// Everything on the internet. Only names that end in `onion` need no certificate.
fn internet() -> Site {
    Site::answering(|request| {
        let address = path(request);
        page(&format!(
            "<title>Shop</title><p>This is {address}.</p><p>Cookies: {}.</p>\
             <button onclick=\"out.textContent = 'You bought an owl.'\">Buy</button><p id=out></p>",
            common::header(request, "Cookie"),
        ))
    })
}

#[test]
fn from_afar_there_are_only_clean_pages() {
    let (internet, home) = (internet(), Site::new("<p>The secrets of the person</p>"));
    // The person allowed their home network, but for programs on this computer. And programs there have
    // to ask, but this one is paired.
    let rights = json!({ "asks": true, "home": true });
    let Some(mut claude) = Afar::start(&rights, &internet, &home.address()) else { return };
    home.wait_for("/");

    let list = claude.ask("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.len() > 10);
    // The person has a page in front, but it isn't for this one.
    let (text, failed) = claude.call("read_open_page", json!({}));
    assert!(failed && text.contains("only gives you clean pages"), "{text}");

    // It says nothing about clean pages, and gets one.
    let (text, failed) = claude.call("open_page", json!({ "address": "http://shop.onion/owls" }));
    assert!(!failed && text.contains("This is /owls."), "{text}");
    let page = tab(&text).to_owned();
    assert!(page.starts_with('c'), "{page}");
    let button = text.split("[e").nth(1).unwrap().split(' ').next().unwrap();
    let click = json!({ "tab": page, "ref": format!("e{button}") });
    let (text, failed) = claude.call("click", click);
    assert!(!failed && text.contains("You bought an owl."), "{text}");

    // Nothing of the computer or the home network opens, in no way.
    let secret = home.address();
    for (tool, arguments) in [
        ("open_page", json!({ "address": secret })),
        ("open_page", json!({ "address": secret, "clean": false })),
        ("open_page", json!({ "address": secret, "tab": page })),
        ("read_pages", json!({ "addresses": [secret] })),
        ("collect_rows", json!({ "address": secret })),
        ("read_page", json!({ "tab": "t0000000001" })),
        ("read_page", json!({ "tab": "c0000000001" })),
        ("open_page", json!({ "address": "file:///etc/passwd" })),
    ] {
        let (text, failed) = claude.call(tool, arguments);
        assert!(failed || tool == "read_pages", "{tool}: {text}");
        assert!(!text.contains("secrets") && !text.contains("root:"), "{tool}: {text}");
        assert!(!text.contains("change that"), "{tool}: {text}");
    }
    let code = format!("return fetch('{secret}').then(a => a.text(), () => 'nothing')");
    let (text, _) = claude.call("run_script", json!({ "tab": page, "code": code }));
    assert!(!text.contains("secrets"), "{text}");
    assert_eq!(home.paths(), [""; 0]);

    // There is no file that it couldn't open anyway.
    let code = "return 'x'.repeat(200000)";
    let (text, _) = claude.call("run_script", json!({ "tab": page, "code": code }));
    assert!(text.contains("no file"), "{}", &text[text.len() - 500..]);
    assert!(!claude.folder.path().join("agent-files").exists());

    // The tab of the person stayed as it was, and none is new.
    let (text, failed) = claude.call("close_tab", json!({ "tab": page }));
    assert!(!failed, "{text}");
}

#[test]
fn the_person_ends_it_at_any_time() {
    let internet = internet();
    let start = "http://person.onion/";
    let Some(mut claude) = Afar::start(&json!({}), &internet, start) else { return };
    let read = json!({ "addresses": ["http://shop.onion/"] });
    let (text, failed) = claude.call("read_pages", read.clone());
    assert!(!failed && text.contains("This is /."), "{text}");

    // They only want it to read.
    allow(&claude.folder, &json!({ "acts": false }));
    let (text, _) = claude.call("open_page", json!({ "address": "http://shop.onion/" }));
    let click = json!({ "tab": tab(&text), "x": 1, "y": 1 });
    assert!(claude.call("click", click).0.contains("lets agents only read"));
    // They turn off all agents.
    allow(&claude.folder, &json!({ "allowed": false }));
    let (text, failed) = claude.call("read_pages", read);
    assert!(failed && text.contains("turned agents off"), "{text}");

    // Remote agents are off, or their time is over. Then nobody listens any more.
    choose(&claude.folder, claude.port, 0);
    let start = Instant::now();
    while claude.is_open() {
        assert!(start.elapsed() < PATIENCE, "still open");
        thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn it_is_off_at_first() {
    let Some(agent) = Agent::start(&json!({}), None) else { return };
    // The file is only there once the person chose something.
    assert!(!agent.folder.path().join("remote").exists());
    let children = common::processes(agent.window.id());
    assert!(!children.is_empty());
    #[cfg(not(windows))]
    for child in children {
        let command = fs::read_to_string(format!("/proc/{}/cmdline", child.id)).unwrap_or_default();
        assert!(!command.contains("--front-desk"), "{command}");
    }
}
