//! Websites must not be able to recognise someone on another website.
//!
//! `news`, `shop` and `widget` are three websites. The first two show `widget`, which tries to
//! find out whether the same person visits both.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::thread;

use common::{
    Site, answer, header, hedgewren, lead_here, page, page_processes, path, redirect, run, stdout,
};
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
fn visit(port: u16, paths: &[&str]) -> Command {
    let folder = TempDir::new().unwrap();
    let addresses: Vec<_> = paths
        .iter()
        .map(|path| path.split_once('/').unwrap())
        .map(|(name, path)| format!("http://{name}.localhost:{port}/{path}"))
        .collect();
    let addresses: Vec<_> = addresses.iter().map(String::as_str).collect();
    let mut browser = hedgewren(&addresses, folder.path());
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
    assert!(run(visit(site.port, &visits)).status.success());

    let requests: Vec<_> = site.requests.try_iter().collect();
    // On its own page, the widget asks for its icon with its cookies. Only the header `Referer` says
    // whose page that is.
    let asked_by_others =
        |request: &&String| is_for(request, "widget") && !request.contains("in=widget");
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
    assert!(run(visit(site.port, &visits)).status.success());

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

#[test]
fn a_page_moves_to_the_process_of_its_own_site() {
    let new_site = || {
        Site::answering(|request| {
            let widget = header(request, "Host").replace("shop", "widget");
            let shop = header(request, "Host").replace("news", "shop");
            match path(request) {
                "/start" => page("<img src='/wait'><script>location = '/leave'</script>"),
                "/around" => page(&format!("<iframe src='http://{shop}/leave'></iframe>")),
                "/leave" => redirect("302 Found", &format!("http://{widget}/arrive#part")),
                "/arrive" => page("<script>new Image().src = '/ran?at=' + location</script>"),
                _ => answer(&[], ""),
            }
        })
    };
    // The page that leaves is in one process and the one that arrives in another. If the first
    // one could read the answer, a hacked page would see any website the way the person sees it.
    for (visit_to, processes) in [("shop/start", 2), ("news/around", 3)] {
        let site = new_site();
        let output = run(visit(site.port, &[visit_to]));
        assert!(output.status.success());
        assert_eq!(page_processes(&output).len(), processes);
        let ran = format!("/ran?at=http://widget.localhost:{}/arrive#part", site.port);
        let ran = ran.split('#').next().unwrap();
        assert!(site.paths().iter().any(|path| path == ran), "the page didn't run");
    }
}

#[test]
fn a_form_arrives_at_another_site() {
    let site = Site::answering(|request| {
        let widget = header(request, "Host").replace("shop", "widget");
        let [_, kind, ..] = path(request).split('/').collect::<Vec<_>>()[..] else { panic!() };
        match kind {
            "send" => page(&format!(
                "<img src='/wait'><form method=post action='{}'><input name=a value=b></form>
                 <script>document.forms[0].submit()</script>",
                path(request).replace("send", "pass")
            )),
            "pass" => {
                let status = path(request).rsplit('/').next().unwrap();
                redirect(&format!("{status} Moved"), &format!("http://{widget}/arrive/{status}"))
            }
            _ => page("<p>here</p>"),
        }
    });
    assert!(run(visit(site.port, &["shop/send/302", "shop/send/307"])).status.success());
    let requests: Vec<_> = site.requests.try_iter().collect();
    let arrived = |status: &str| {
        let line = format!("/arrive/{status}");
        requests.iter().find(|request| path(request) == line).expect("nothing arrived")
    };
    assert!(arrived("302").starts_with("GET "));
    assert_eq!(header(arrived("302"), "Content-Length"), "");
    assert_eq!(header(arrived("302"), "Content-Type"), "");
    assert!(arrived("307").starts_with("POST "));
    assert_eq!(header(arrived("307"), "Content-Length"), "a=b".len().to_string());
}

#[test]
fn two_sites_that_lead_to_each_other_are_a_failure() {
    let site = Site::answering(|request| {
        let host = header(request, "Host");
        let (from, to) = if is_for(request, "news") { ("news", "shop") } else { ("shop", "news") };
        redirect("302 Found", &format!("http://{}/", host.replace(from, to)))
    });
    let output = run(visit(site.port, &["news/"]));
    assert!(!output.status.success());
    assert!(stdout(&output).contains("Circles"));
    assert!(site.paths().len() <= 22);
}

/// A connection that stays open is as good as a name: whoever is on the other side knows that
/// everything on it is from the same person.
#[test]
fn a_widget_never_sees_two_sites_on_one_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, requests) = channel();
    thread::spawn(move || {
        for (number, stream) in listener.incoming().map_while(Result::ok).enumerate() {
            let sender = sender.clone();
            thread::spawn(move || {
                let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
                loop {
                    let head: Vec<_> = lines.by_ref().take_while(|line| !line.is_empty()).collect();
                    let Some(first) = head.first() else { return };
                    let request = head.join("\n");
                    let host = header(&request, "Host");
                    let name = host.split('.').next().unwrap();
                    let kind = if name == "widget" {
                        let _ = sender.send((number, first.clone()));
                        "text/javascript"
                    } else {
                        "text/html"
                    };
                    let body = match name {
                        "widget" => String::new(),
                        _ => format!(
                            "<script src='http://{}/?in={name}'></script>",
                            host.replace(name, "widget")
                        ),
                    };
                    let answer = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\n\
                         Content-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    if (&stream).write_all(answer.as_bytes()).is_err() {
                        return;
                    }
                }
            });
        }
    });
    assert!(run(visit(port, &["news/1", "shop/1", "news/2", "shop/2"])).status.success());
    let requests: Vec<_> = requests.try_iter().collect();
    let of = |name: &str| -> Vec<_> {
        let mark = format!("GET /?in={name} ");
        requests.iter().filter(|(_, first)| first.starts_with(&mark)).map(|(it, _)| *it).collect()
    };
    let (news, shop) = (of("news"), of("shop"));
    assert_eq!((news.len(), shop.len()), (2, 2), "{requests:?}");
    assert!(!news.iter().any(|connection| shop.contains(connection)), "{requests:?}");
    // On one website, a connection that is open already saves time.
    assert_eq!((news[0], shop[0]), (news[1], shop[1]), "{requests:?}");
}
