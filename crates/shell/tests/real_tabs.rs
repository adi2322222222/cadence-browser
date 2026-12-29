//! An agent from afar in real tabs: it works in the window of the person, where websites know it as
//! them, and the person decides about each website. These tests click in the window, so they are in a
//! file of their own and nothing else is on the screen.

mod common;

use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use common::afar::{Afar, tab};
use common::agent::allow;
use common::window::Window;
use common::{Site, answer, header, page, path};
use serde_json::{Value, json};

/// Everything on the internet. A visit to `/login` signs someone in, and every page tells how big it
/// is and who it knows.
fn internet() -> Site {
    Site::answering(|request| {
        let (host, address) = (header(request, "Host"), path(request));
        let html = format!(
            "<title>{address}</title><body style='margin: 0; height: 3000px'>
             <p>This is {address} at {host}.</p><p>Cookies: {}.</p><p id=size></p>
             <button onclick=\"fetch('/agent-pressed'); out.textContent = 'Pressed.'\">Press</button>
             <a href=http://bank.onion/money>To the bank</a><p id=out></p>
             <button style='position: fixed; inset: 300px 0 0 0; width: 100%'
                     onclick=\"fetch('/person-pressed'); document.title = 'The person was here'\">Big</button>
             <script>
                 size.textContent = `Size: ${{innerWidth}} by ${{innerHeight}}.`;
                 fetch(`/size/${{innerWidth}}/${{innerHeight}}`);
             </script>",
            header(request, "Cookie"),
        );
        match address {
            "/login" => answer(
                &["Content-Type: text/html", "Set-Cookie: person=ana; Max-Age=9999; Path=/"],
                &html,
            ),
            _ if address.starts_with("/size") || address.ends_with("pressed") => answer(&[], ""),
            _ => page(&html),
        }
    })
}

/// How big the page is that this website sent last.
fn size(site: &Site) -> String {
    let sizes = site.paths().into_iter().rev().find(|path| path.starts_with("/size/"));
    let size = sizes.expect("the page says how big it is");
    size["/size/".len()..].replace('/', " by ")
}

fn open(claude: &mut Afar, address: &str) -> (String, bool) {
    claude.call("open_page", json!({ "address": address }))
}

fn reference(text: &str, name: &str) -> Value {
    let thing = text.split("[e").skip(1).find(|thing| thing.contains(name));
    let thing = thing.unwrap_or_else(|| panic!("no {name} in {text}"));
    json!(format!("e{}", thing.split(' ').next().unwrap()))
}

#[test]
fn a_real_tab_is_in_the_window_of_the_person() {
    let _alone = MOUSE.lock().unwrap_or_else(PoisonError::into_inner);
    let (internet, home) = (internet(), Site::new("<p>The secrets of the person</p>"));
    // The person allowed their home network, but for programs on this computer.
    let mut rights = json!({ "tabs_afar": true, "asks_sites": false, "home": true });
    let Some(mut claude) = Afar::start(&rights, &internet, "http://shop.onion/login") else {
        return;
    };
    internet.wait_for("/login");
    thread::sleep(Duration::from_secs(2));
    let own = size(&internet);

    // It is the same browser: the same size, and the website knows the person.
    let (text, failed) = open(&mut claude, "shop.onion/owls");
    assert!(!failed && text.contains("This is /owls"), "{text}");
    assert!(text.contains("Cookies: person=ana."), "{text}");
    assert!(text.contains(&format!("Size: {own}.")), "it isn't {own}: {text}");
    let page = tab(&text).to_owned();
    assert!(page.starts_with('t'), "{page}");

    // It can use the tab and look at it, whatever the person has in front.
    let press = json!({ "tab": page, "ref": reference(&text, "Press") });
    let (text, failed) = claude.call("click", press);
    assert!(!failed && text.contains("Pressed."), "{text}");
    let (text, failed) = claude.call("take_screenshot", json!({ "tab": page }));
    assert!(!failed, "{text}");

    // A second address gets a tab of its own, and a clean page knows nobody.
    let (text, _) = open(&mut claude, "http://shop.onion/wrens");
    let other = tab(&text).to_owned();
    assert_ne!(page, other);
    let clean = json!({ "address": "http://shop.onion/clean", "clean": true });
    let (text, failed) = claude.call("open_page", clean);
    assert!(!failed && tab(&text).starts_with('c') && text.contains("Cookies: ."), "{text}");

    // Nothing at home opens, in no way.
    let secret = home.address();
    for arguments in [
        json!({ "address": secret }),
        json!({ "address": secret, "tab": page }),
        json!({ "address": "file:///etc/passwd" }),
    ] {
        let (text, failed) = claude.call("open_page", arguments);
        assert!(failed && !text.contains("secrets") && !text.contains("root:"), "{text}");
    }
    assert_eq!(home.paths(), [""; 0]);

    // It can close its tabs, and go on with the page that the person has in front.
    for page in [&other, &page] {
        let (text, failed) = claude.call("close_tab", json!({ "tab": page }));
        assert!(!failed, "{text}");
        assert!(claude.call("read_page", json!({ "tab": page })).1);
    }
    let (text, failed) = claude.call("read_open_page", json!({}));
    assert!(!failed && text.contains("This is /login"), "{text}");
    let front = tab(&text).to_owned();

    // The person wants clean pages again. That counts at once.
    rights["tabs_afar"] = json!(false);
    allow(&claude.folder, &rights);
    let (text, failed) = claude.call("read_page", json!({ "tab": front }));
    assert!(failed && !text.contains("This is"), "{text}");
    let (text, failed) = open(&mut claude, "http://shop.onion/owls");
    assert!(!failed && tab(&text).starts_with('c') && text.contains("Cookies: ."), "{text}");
}

/// The buttons of the question at the bottom of the window.
const THIS_TIME: (i32, i32) = (575, 721);
const NO: (i32, i32) = (747, 721);
/// The button on the card of the agent that leads to its tab.
const GO_THERE: (i32, i32) = (844, 657);
/// The big button in the page.
const IN_THE_PAGE: (i32, i32) = (700, 450);

/// Only one window at a time gets the clicks.
static MOUSE: Mutex<()> = Mutex::new(());

#[test]
fn the_person_decides_about_each_website() {
    let _alone = MOUSE.lock().unwrap_or_else(PoisonError::into_inner);
    let internet = internet();
    let rights = json!({ "tabs_afar": true });
    let start = "http://person.onion/login";
    let Some(mut claude) = Afar::start(&rights, &internet, start) else { return };
    let Some(window) = Window::of(claude.window.id()) else { return };
    window.wait_for("/login");
    thread::sleep(Duration::from_secs(1));
    internet.paths();

    // Nobody answers, so the website hears nothing, and neither does the agent.
    let begin = Instant::now();
    let (text, failed) = open(&mut claude, "http://shop.onion/owls");
    assert!(failed && text.contains("haven't answered yet"), "{text}");
    assert!(begin.elapsed() > Duration::from_secs(20));
    assert_eq!(internet.paths(), [""; 0]);

    window.click(THIS_TIME);
    let (text, failed) = open(&mut claude, "http://shop.onion/owls");
    assert!(!failed && text.contains("This is /owls"), "{text}");
    let page = tab(&text).to_owned();

    // A link leads to another website, and the person says no to that one.
    let link = json!({ "tab": page, "ref": reference(&text, "To the bank") });
    let (text, failed) = thread::scope(|scope| {
        let answer = scope.spawn(|| claude.call("click", link));
        thread::sleep(Duration::from_secs(6));
        window.click(NO);
        answer.join().unwrap()
    });
    assert!(failed && text.contains("didn't let you use bank.onion"), "{text}");
    for (tool, arguments) in [
        ("read_page", json!({ "tab": page })),
        ("take_screenshot", json!({ "tab": page })),
        ("page_log", json!({ "tab": page })),
        ("click", json!({ "tab": page, "x": 20, "y": 400 })),
        ("run_script", json!({ "tab": page, "code": "return document.body.innerText" })),
        ("open_page", json!({ "address": "http://www.bank.onion/" })),
    ] {
        let (text, failed) = claude.call(tool, arguments);
        assert!(failed && !text.contains("This is /money"), "{tool}: {text}");
    }
    // The website that they allowed still opens in the same tab.
    let again = json!({ "address": "http://shop.onion/wrens", "tab": page });
    let (text, failed) = claude.call("open_page", again);
    assert!(!failed && text.contains("This is /wrens"), "{text}");
    assert_eq!(tab(&text), page);
    internet.paths();

    // The person goes there and uses the same tab, and the agent still has it.
    window.click_until(GO_THERE, "/wrens");
    window.click_until(IN_THE_PAGE, "The person was here");
    internet.wait_for("/person-pressed");
    let (text, failed) = claude.call("read_page", json!({ "tab": page }));
    assert!(!failed && text.contains("Title: The person was here"), "{text}");
    let press = json!({ "tab": page, "ref": reference(&text, "Press") });
    let (text, failed) = claude.call("click", press);
    assert!(!failed && text.contains("Pressed."), "{text}");
}
