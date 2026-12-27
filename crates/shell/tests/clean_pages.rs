//! Clean pages: what an agent opens beside the tabs of the person, signed in nowhere.
//!
//! As in `agent.rs`, nothing is tested without a screen.

mod common;

use std::collections::HashSet;
use std::thread;
use std::time::{Duration, Instant};

use common::agent::{agent, allow};
use common::{Site, answer, header, page, path};
use serde_json::{Value, json};

/// Says who is signed in, and signs in whoever asks for `/in/<name>`.
fn door() -> Site {
    Site::answering(|request| {
        let name = path(request).strip_prefix("/in/");
        let cookie = name.map(|name| format!("Set-Cookie: who={name}; Path=/; Max-Age=9999"));
        let store = name.map(|name| format!("localStorage.who = '{name}';"));
        let html = format!(
            "<title>Door</title><p id=out></p><script>{}
                out.textContent = `cookie ${{document.cookie || 'none'}}, ` +
                    `stored ${{localStorage.who || 'none'}}, ` +
                    `sent {}.`;</script>",
            store.unwrap_or_default(),
            match header(request, "Cookie") {
                "" => "none",
                cookie => cookie,
            },
        );
        let mut headers = vec!["Content-Type: text/html"];
        headers.extend(cookie.as_deref());
        answer(&headers, &html)
    })
}

fn at(site: &Site, path: &str) -> Value {
    json!({ "address": format!("{}{path}", site.address()), "clean": true, "tab": null })
}

#[test]
fn a_clean_page_knows_nothing_about_the_person() {
    let site = door();
    let mut agent = agent!(&json!({}), Some(&format!("{}in/person", site.address())));
    let nobody = "cookie none, stored none, sent none.";
    let clean = agent.call("open_page", at(&site, "clean"));
    assert!(clean.text.contains(nobody), "{}", clean.text);
    assert!(clean.text.contains("nobody is signed in"), "{}", clean.text);

    // The person's tab is still in front and as it was, and nothing gets there either.
    let signed = agent.call("open_page", at(&site, "in/agent"));
    assert!(signed.text.contains("stored agent"), "{}", signed.text);
    let person = "cookie who=person, stored person, sent who=person.";
    let theirs = agent.call("read_open_page", json!({}));
    assert!(theirs.text.contains("stored person"), "{}", theirs.text);
    agent.tab = theirs.tab();
    assert!(agent.open(&site.address()).text.contains(person));

    // All clean pages know the same, or signing in would be of no use.
    let other = agent.call("open_page", at(&site, "clean"));
    let agents = "cookie who=agent, stored agent, sent who=agent.";
    assert!(other.text.contains(agents), "{}", other.text);

    // After the last one, all of it is gone.
    for page in [&clean, &signed, &other] {
        assert!(!agent.call("close_tab", json!({ "tab": page.tab() })).failed);
    }
    let new = agent.call("open_page", at(&site, "clean"));
    assert!(new.text.contains(nobody), "{}", new.text);
    assert!(agent.open(&site.address()).text.contains(person));
}

#[test]
fn an_agent_can_use_several_clean_pages_at_once() {
    let site = Site::answering(|request| {
        page(&format!(
            "<p>This is {}.</p><button onclick=\"setTimeout(() => out.textContent = 'done', 2000)\">
                Start</button><p id=out></p>",
            path(request)
        ))
    });
    let mut agent = agent!(&json!({}), Some(&site.address()));
    let opened = agent.call_all("open_page", (0..4).map(|page| at(&site, &format!("page-{page}"))));
    for (number, page) in opened.iter().enumerate() {
        assert!(page.text.contains(&format!("This is /page-{number}.")), "{}", page.text);
    }
    let tabs: HashSet<_> = opened.iter().map(|page| page.tab().to_string()).collect();
    assert_eq!(tabs.len(), 4);

    // Every page waits two seconds after a click, and all of them do that at the same time.
    let clicks: Vec<_> = opened
        .iter()
        .map(|page| json!({ "tab": page.tab(), "ref": page.reference("Start") }))
        .collect();
    let start = Instant::now();
    assert!(agent.call_all("click", clicks).iter().all(|click| !click.failed));
    let waits = opened.iter().map(|page| json!({ "tab": page.tab(), "text": "done" }));
    assert!(agent.call_all("wait_for", waits).iter().all(|page| !page.failed));
    assert!(start.elapsed() < Duration::from_secs(6), "{:?}", start.elapsed());

    let pictures = opened.iter().map(|page| json!({ "tab": page.tab() }));
    assert!(agent.call_all("take_screenshot", pictures).iter().all(|page| page.picture.is_some()));
    // The person sees their own page all the time.
    assert!(agent.call("read_open_page", json!({})).text.contains("This is /."));
}

#[test]
fn clean_pages_can_open_others_but_not_without_end() {
    let site = Site::answering(|request| match path(request) {
        "/window" => page("<button onclick='window.close()'>Close</button>"),
        path => page(&format!(
            "<p>This is {path}</p><button onclick=\"window.open('/window')\">Open</button>"
        )),
    });
    let mut agent = agent!(&json!({}), None);
    let first = agent.call("open_page", at(&site, "first"));
    let open = json!({ "tab": first.tab(), "ref": first.reference("Open") });
    let window = agent.call("click", open.clone());
    assert!(window.text.contains("This is a new page"), "{}", window.text);
    assert!(window.text.contains("button: Close"), "{}", window.text);
    assert_ne!(window.tab(), first.tab());
    let close = json!({ "tab": window.tab(), "ref": window.reference("Close") });
    let back = agent.call("click", close);
    assert_eq!(back.tab(), first.tab());
    assert!(back.text.contains("closed itself"), "{}", back.text);

    // The page and seven more are as many as there can be.
    let more = agent.call_all("open_page", (0..7).map(|_| at(&site, "more")));
    assert!(more.iter().all(|page| !page.failed));
    let refused = agent.call("open_page", at(&site, "more"));
    assert!(refused.failed && refused.text.contains("8 clean pages"), "{}", refused.text);
    let refused = agent.call("click", open);
    assert_eq!(refused.tab(), first.tab());
    assert!(refused.text.contains("wanted to open one more"), "{}", refused.text);

    // One that is closed makes room, and nobody can use it any more.
    assert!(!agent.call("close_tab", json!({ "tab": more[0].tab() })).failed);
    let gone = agent.call("read_page", json!({ "tab": more[0].tab() }));
    assert!(gone.failed && gone.text.contains("not open any more"), "{}", gone.text);
    assert!(!agent.call("open_page", at(&site, "more")).failed);
}

#[test]
fn the_persons_choices_hold_in_clean_pages_too() {
    let site = Site::new("<button onclick='document.title = 1'>Buy</button><p>fine</p>");
    let rights = |acts, home, allowed| json!({ "asks": false, "acts": acts, "home": home, "allowed": allowed });
    let mut agent = agent!(&json!({ "acts": false }), None);
    let opened = agent.call("open_page", at(&site, ""));
    assert!(opened.text.contains("fine"), "{}", opened.text);
    let buy = json!({ "tab": opened.tab(), "ref": opened.reference("Buy") });
    let refused = agent.call("click", buy.clone());
    assert!(refused.failed && refused.text.contains("only read"), "{}", refused.text);
    allow(&agent.folder, &rights(true, true, true));
    assert!(!agent.call("click", buy).failed);

    // Without the right for the home network, a page from there closes and no other one opens.
    allow(&agent.folder, &rights(true, false, true));
    let read = json!({ "tab": opened.tab() });
    let gone = agent.call("read_page", read.clone());
    assert!(gone.failed && gone.text.contains("not open any more"), "{}", gone.text);
    let refused = agent.call("open_page", at(&site, ""));
    assert!(refused.failed && refused.text.contains("under Agent"), "{}", refused.text);

    // Without any right, all of them close at once, also while the agent does something there.
    allow(&agent.folder, &rights(true, true, true));
    let pages = agent.call_all("open_page", [at(&site, ""), at(&site, "")]);
    let wait = agent.begin("wait_for", json!({ "tab": pages[0].tab(), "seconds": 30 }));
    thread::sleep(Duration::from_secs(1));
    allow(&agent.folder, &rights(true, true, false));
    assert!(agent.end(wait).text.contains("turned agents off"));
    allow(&agent.folder, &rights(true, true, true));
    let reads = pages.iter().map(|page| json!({ "tab": page.tab() }));
    for gone in agent.call_all("read_page", reads) {
        assert!(gone.failed && gone.text.contains("not open any more"), "{}", gone.text);
    }
}
