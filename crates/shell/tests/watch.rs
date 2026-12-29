//! Someone watches an agent: the clean page in which it works fills their window, live, and they can
//! use it like a page of their own, also while the agent waits for just that. This test clicks and
//! types in the window, so it has a file of its own and nothing else is on the screen.

mod common;

use std::thread;
use std::time::{Duration, Instant};

use common::agent::agent;
use common::window::Window;
use common::{Site, answer, page, path};
use serde_json::json;

/// Tells the website once in a while how many pictures it has made, and what someone does there. The
/// upper half is a button, and the lower half a field.
fn moving(title: &str) -> String {
    page(&format!(
        "<title>{title}</title><style>
            body {{ height: 5000px }}
            p {{ position: fixed; z-index: 1 }}
            button, input {{ position: fixed; left: 0; width: 100%; height: 50%; border: 0 }}
            button {{ top: 0 }}
            input {{ top: 50% }}
        </style><p id=box>box</p><button>Press</button><input aria-label=Name><script>
            let pictures = 0;
            const move = () => {{
                box.style.marginLeft = `${{++pictures % 200}}px`;
                requestAnimationFrame(move);
            }};
            move();
            setInterval(() => fetch(`/{title}/${{pictures}}`), 250);
            document.querySelector('button').onclick = () => {{
                fetch('/click/{title}');
                box.textContent = 'Thank you';
            }};
            document.querySelector('input').oninput = event =>
                fetch(`/typed/${{event.target.value}}`);
            onscroll = () => fetch('/scrolled');
            const tell = () => fetch(`/size/{title}/${{innerWidth}}x${{innerHeight}}`);
            setInterval(tell, 250);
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
const BACK: (i32, i32) = (1175, 34);
/// The button and the field of the page.
const BUTTON: (i32, i32) = (700, 250);
const FIELD: (i32, i32) = (700, 600);

/// Waits until the website heard of this.
fn hears(site: &Site, wanted: &str) {
    let start = Instant::now();
    let mut heard = Vec::new();
    while !heard.iter().any(|path| path == wanted) {
        assert!(start.elapsed() < Duration::from_secs(10), "no {wanted}, but {heard:?}");
        thread::sleep(Duration::from_millis(5));
        heard.extend(site.paths());
    }
}

#[test]
fn a_person_uses_the_page_of_an_agent() {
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

    thread::sleep(Duration::from_secs(1));
    let paths = site.paths();
    let mine = paths.iter().rev().find_map(|path| path.strip_prefix("/size/mine/")).unwrap();
    window.click_until(ROW, "theirs");
    hears(&site, &format!("/size/theirs/{mine}"));
    let time = Duration::from_secs(3);
    let watched = pictures(&site, "theirs", time);
    let behind = pictures(&site, "mine", time);
    println!("in 3 seconds: {watched} pictures of the page, {behind} of the one behind it");
    assert!(watched > 10 && behind < 5);

    // The agent asked the person to press the button, and waits for what comes out of it.
    let wait = json!({ "tab": theirs.tab(), "text": "Thank you", "seconds": 20 });
    let wait = agent.begin("wait_for", wait);
    thread::sleep(Duration::from_secs(1));
    window.click(BUTTON);
    hears(&site, "/click/theirs");
    let waited = agent.end(wait);
    assert!(!waited.failed && waited.text.contains("Thank you"), "{}", waited.text);
    assert!(waited.text.contains("The person clicked"), "{}", waited.text);

    window.click(FIELD);
    window.write("hi");
    hears(&site, "/typed/hi");
    window.scroll(FIELD);
    hears(&site, "/scrolled");

    // Both use the page at the same time, and nothing of the person gets lost.
    let field = theirs.reference("Name");
    let calls: Vec<_> = (0..6)
        .map(|count| {
            let text = format!("line {count}");
            let what = json!({ "tab": theirs.tab(), "ref": field, "text": text, "submit": true });
            agent.begin("type_text", what)
        })
        .collect();
    (0..8).for_each(|_| window.click(BUTTON));
    calls.into_iter().for_each(|call| drop(agent.end(call)));
    thread::sleep(Duration::from_secs(1));
    let clicks = site.paths().into_iter().filter(|path| path == "/click/theirs").count();
    assert_eq!(clicks, 8);

    let press = json!({ "tab": theirs.tab(), "ref": theirs.reference("Press") });
    assert!(!agent.call("click", press).failed);
    hears(&site, "/click/theirs");

    window.click_until(BACK, "mine");
    window.click_until(ROW, "theirs");
    // When the agent closes it, the person is back in their own tab.
    assert!(!agent.call("close_tab", json!({ "tab": theirs.tab() })).failed);
    window.wait_for("mine");
}
