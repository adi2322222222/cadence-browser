//! Websites must not be able to recognise someone on another website.
//!
//! `news`, `shop` and `widget` are three websites. The first two show `widget`, which tries to
//! find out whether the same person visits both.

mod common;

use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use common::{Site, answer, cadence, header, lead_here, page, path, run};
use tempfile::TempDir;

/// Remembers a visitor in every way that works, after reporting what it already knew.
const RECOGNISE: &str = "<body><script>
    const where = new URLSearchParams(location.search).get('in');
    const known = [
        document.cookie.replace(/^script=/, ''),
        localStorage.visitor ?? '',
        sessionStorage.visitor ?? '',
    ];
    new Image().src = `/known?in=${where}&cookie=${known[0]}&local=${known[1]}&tab=${known[2]}`;
    document.cookie = `script=${where}`;
    localStorage.visitor = sessionStorage.visitor = where;
    const others = new BroadcastChannel('visitors');
    others.onmessage = event => { new Image().src = `/heard?in=${where}&from=${event.data}`; };
    addEventListener('storage', event => {
        new Image().src = `/heard?in=${where}&from=${event.newValue}`;
    });
    others.postMessage(where);
    fetch(`/fetched?in=${where}`);
    new WebSocket(`ws://${location.host}/socket?in=${where}`);
    new Worker(`/worker.js?in=${where}`);
</script>";

/// Opens the paths one after the other. The first part of each path is the name of the website.
fn visit(site: &Site, paths: &[&str]) -> Command {
    let folder = TempDir::new().unwrap();
    let addresses: Vec<_> = paths
        .iter()
        .map(|path| path.split_once('/').unwrap())
        .map(|(name, path)| format!("http://{name}.localhost:{}/{path}", site.port))
        .collect();
    let addresses: Vec<_> = addresses.iter().map(String::as_str).collect();
    let mut browser = cadence(&addresses, folder.path());
    lead_here(
        &mut browser,
        folder.path(),
        &["news.localhost", "shop.localhost", "widget.localhost"],
    );
    // The browser deletes its own files, and this folder goes with the test's.
    let _ = folder.keep();
    browser
}

fn is_for(request: &str, name: &str) -> bool {
    header(request, "Host").starts_with(&format!("{name}.localhost"))
}

#[test]
fn a_widget_cannot_recognise_a_visitor_on_two_sites() {
    let answers = AtomicU32::new(0);
    let site = Site::answering(move |request| {
        if !is_for(request, "widget") {
            let name = header(request, "Host").split('.').next().unwrap().to_owned();
            let widget = header(request, "Host").replace(&name, "widget");
            return page(&format!(
                "<link rel=icon href='http://{widget}/icon.png'>
                 <iframe src='http://{widget}/widget?in={name}'></iframe>
                 <img src='http://{widget}/picture'>
                 <script src='http://{widget}/script.js'></script>"
            ));
        }
        let number = answers.fetch_add(1, Ordering::Relaxed);
        let mark = format!("Set-Cookie: header={number}; Path=/");
        let tag = format!("ETag: \"{number}\"");
        let keep = "Cache-Control: max-age=3600";
        match path(request).split('?').next().unwrap() {
            "/widget" => answer(&["Content-Type: text/html", &mark], RECOGNISE),
            "/script.js" => answer(&["Content-Type: text/javascript", keep, &tag, &mark], ""),
            "/icon.png" => answer(&["Content-Type: image/png", keep, &tag, &mark], ""),
            "/worker.js" => answer(
                &["Content-Type: text/javascript", &mark],
                "fetch('/worked' + location.search)",
            ),
            _ => answer(&["Content-Type: image/png", &mark], ""),
        }
    });
    // The widget also gets a visit of its own first, so that it already knows this person.
    let visits = ["widget/widget?in=widget", "news/", "shop/", "news/again"];
    assert!(run(visit(&site, &visits)).status.success());

    let requests: Vec<_> = site.requests.try_iter().collect();
    // The browser asks for `/favicon.ico` only for the page in the tab.
    let asked_by_others = |request: &&String| {
        let path = path(request);
        is_for(request, "widget") && !path.contains("in=widget") && path != "/favicon.ico"
    };
    for request in requests.iter().filter(asked_by_others) {
        assert_eq!(header(request, "Cookie"), "", "{request}");
        assert_eq!(header(request, "If-None-Match"), "", "{request}");
    }

    let paths: Vec<_> = requests.iter().map(|request| path(request)).collect();
    let known: Vec<_> = paths.iter().filter(|path| path.starts_with("/known")).collect();
    assert_eq!(
        known,
        [
            &"/known?in=widget&cookie=header=0&local=&tab=",
            &"/known?in=news&cookie=&local=&tab=",
            &"/known?in=shop&cookie=&local=&tab=",
            // It may remember what it stored on the same website.
            &"/known?in=news&cookie=&local=news&tab=",
        ]
    );
    // On its own website, everything it sends has its cookies.
    for path in ["/fetched", "/socket", "/worker.js", "/worked"] {
        let request =
            requests.iter().find(|request| request.contains(&format!("{path}?in=widget")));
        let request = request.unwrap_or_else(|| panic!("no {path} in {paths:?}"));
        assert!(header(request, "Cookie").contains("script=widget"), "{request}");
    }
    // The page before stays open, so a message or an event could reach it.
    assert!(!paths.iter().any(|path| path.starts_with("/heard")), "{paths:?}");
    // Both websites have to download a file, or it could be a different one for each visitor.
    for file in ["/script.js", "/icon.png"] {
        let downloads = paths.iter().filter(|path| **path == file).count();
        assert_eq!(downloads, 2, "{file} in {paths:?}");
    }
}

#[test]
fn cookies_stay_home_when_another_site_sends_someone() {
    let set = "<script>document.cookie = 'strict=1; SameSite=Strict';
        document.cookie = 'lax=1; SameSite=Lax'; document.cookie = 'plain=1'</script>";
    // The picture keeps this page loading, so that the test waits for the next page.
    let leave = "<img src='/wait'><form id=form method=post></form><script>
        const widget = location.origin.replace('shop', 'widget');
        const [, how] = location.pathname.split('/');
        if (how === 'link') location = widget + '/arrive?by=link';
        if (how === 'code') location = widget + '/arrive?by=code&utm_source=shop';
        if (how === 'form') { form.action = widget + '/arrive?by=form'; form.submit(); }
        </script>";
    let site = Site::answering(move |request| {
        if path(request).starts_with("/arrive") {
            page("<p>here</p>")
        } else {
            page(if is_for(request, "widget") { set } else { leave })
        }
    });
    let visits = ["widget/set", "shop/link", "shop/code", "shop/form", "widget/arrive?by=person"];
    assert!(run(visit(&site, &visits)).status.success());

    let requests: Vec<_> = site.requests.try_iter().collect();
    let cookies = |by: &str| {
        let arrived = requests.iter().rfind(|request| path(request).contains(by));
        header(arrived.unwrap(), "Cookie").to_owned()
    };
    assert_eq!(cookies("by=person"), "strict=1; lax=1; plain=1");
    assert_eq!(cookies("by=link"), "lax=1; plain=1");
    assert_eq!(cookies("by=code"), "lax=1; plain=1");
    // A cookie without a rule may come along for two minutes, which some sign-ins need.
    assert_eq!(cookies("by=form"), "plain=1");
}
