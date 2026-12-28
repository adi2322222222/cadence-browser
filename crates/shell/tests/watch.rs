//! Someone watches an agent: the clean page in which it works fills their window, live, and they
//! can't disturb it by accident. This test clicks in the window, so it has a file of its own and
//! nothing else is on the screen.

mod common;

use std::thread;
use std::time::Duration;

use common::agent::agent;
use common::window::Window;
use common::{Site, answer, page, path};
use serde_json::json;

/// Tells the website once in a while how many pictures it has made, and of every click.
fn moving(title: &str) -> String {
    page(&format!(
        "<title>{title}</title><p id=box>box</p><button>Press</button><script>
            let pictures = 0;
            const move = () => {{
                box.style.marginLeft = `${{++pictures % 200}}px`;
                requestAnimationFrame(move);
            }};
            move();
            setInterval(() => fetch(`/{title}/${{pictures}}`), 250);
            addEventListener('click', () => fetch('/click/{title}'));
        </script>"
    ))
}

/// How many pictures a page made in this time.
fn pictures(site: &Site, title: &str, time: Duration) -> u32 {
    site.paths();
    thread::sleep(time);
    let start = format!("/{title}/");
    let counts =
        site.paths().into_iter().filter_map(|path| path.strip_prefix(&start)?.parse().ok());
    let counts: Vec<u32> = counts.collect();
    counts.last().copied().unwrap_or_default() - counts.first().copied().unwrap_or_default()
}

/// The first of the agent's pages in the sidebar, below the heading and the only tab.
const ROW: (i32, i32) = (120, 259);
/// The button that leads back.
const BACK: (i32, i32) = (1175, 26);
const MIDDLE: (i32, i32) = (700, 400);

#[test]
fn a_person_watches_the_page_of_an_agent() {
    let site = Site::answering(|request| match path(request) {
        "/mine" => moving("mine"),
        "/theirs" => moving("theirs"),
        _ => answer(&[], ""),
    });
    let mut agent = agent!(&json!({}), Some(&format!("{}mine", site.address())));
    let address = format!("{}theirs", site.address());
    let theirs = agent.call("open_page", json!({ "address": address, "clean": true, "tab": null }));
    assert!(!theirs.failed, "{}", theirs.text);
    let Some(window) = Window::of(agent.window.id()) else { return };
    assert_eq!(window.title(), "mine");

    window.click_until(ROW, "theirs");
    let time = Duration::from_secs(3);
    let watched = pictures(&site, "theirs", time);
    let behind = pictures(&site, "mine", time);
    println!("in 3 seconds: {watched} pictures of the page, {behind} of the one behind it");
    assert!(watched > 10 && behind < 5);

    // The clicks of the person go nowhere, and the ones of the agent still do.
    window.click(MIDDLE);
    thread::sleep(Duration::from_secs(1));
    let clicks = |site: &Site| site.paths().iter().filter(|path| path.contains("/click/")).count();
    assert_eq!(clicks(&site), 0);
    let press = json!({ "tab": theirs.tab(), "ref": theirs.reference("Press") });
    assert!(!agent.call("click", press).failed);
    thread::sleep(Duration::from_secs(1));
    assert_eq!(clicks(&site), 1);

    window.click_until(BACK, "mine");
    window.click_until(ROW, "theirs");
    // When the agent closes it, the person is back in their own tab.
    assert!(!agent.call("close_tab", json!({ "tab": theirs.tab() })).failed);
    window.wait_for("mine");
}
