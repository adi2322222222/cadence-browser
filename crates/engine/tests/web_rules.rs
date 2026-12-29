//! What a website forbids its own page, and what no page may do, is never sent. It isn't enough that
//! the page doesn't see the answer. And nothing that a page does may keep others from opening.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, PageEvent, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);
/// Other programs listen here, such as the ones for mail. Websites may never talk to them.
const BAD_PORTS: [u16; 6] = [10080, 6697, 6669, 5061, 4190, 2049];

/// Someone wrote this into the page of another website and wants to send away what is on it.
const HACKED: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,>
    <img src=/secret/picture><link rel=stylesheet href=/secret/sheet><video src=/secret/video></video>
    <iframe src=/secret/frame></iframe><script src=/secret/script></script>
    <img src=/secret/early-picture><link rel=stylesheet href=/secret/early-sheet><script>
        new Image().src = '/secret/image';
        navigator.sendBeacon('/secret/beacon', 'password');
        const request = new XMLHttpRequest();
        request.open('POST', '/secret/request');
        request.send('password');
        fetch('/secret/fetch', { method: 'POST', body: 'password' }).catch(() => done());
        const done = () => setTimeout(() => { document.title = 'tried all'; }, 300);
    </script>";
const POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'";

/// Talks to another program.
const RUDE: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script>
        const address = `http://127.0.0.1:${location.hash.slice(1)}/secret/mail`;
        fetch(address, { mode: 'no-cors', method: 'POST', body: 'password' })
            .then(() => 'sent', () => 'refused').then(title => { document.title = title; });
    </script>";

/// Someone wrote this into a page whose forms may only go to its own website, and which shows no
/// pictures. A page inside that comes from no website may not do more than this one.
const FORMS: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><body><script>
        const elsewhere = `http://127.0.0.1:${location.hash.slice(1)}/`;
        const frame = (address) => {
            const frame = document.createElement('iframe');
            frame.name = `frame-${document.querySelectorAll('iframe').length}`;
            if (address) frame.src = address;
            document.body.append(frame);
            return frame;
        };
        const send = (method, address) => {
            const form = document.createElement('form');
            Object.assign(form, { method, action: address, target: frame().name });
            form.innerHTML = `<input name=port value=${location.hash.slice(1)}>`;
            document.body.append(form);
            form.submit();
        };
        let refused = 0;
        document.addEventListener('securitypolicyviolation', event => {
            if (event.effectiveDirective == 'form-action') refused += 1;
            if (event.blockedURI.includes('onward') && event.blockedURI.includes('secret')) refused += 100;
        });
        send('get', `${elsewhere}secret/get`);
        send('post', `${elsewhere}secret/post`);
        send('get', '/onward');
        send('post', `/onward?port=${location.hash.slice(1)}`);
        send('post', '/allowed');
        const picture = name => `<img src=${elsewhere}secret/${name}>`;
        frame(URL.createObjectURL(new Blob([picture('blob')], { type: 'text/html' })));
        frame(`data:text/html,${picture('data')}`);
        frame('about:blank').onload = event => {
            event.target.contentDocument.body.innerHTML = picture('blank');
        };
        frame().contentDocument.body.innerHTML = picture('empty');
        setTimeout(() => { document.title = `refused ${refused}`; }, 1000);
    </script>";
/// The odd letter used to make the whole of it go away. `connect-src` says nothing about forms, and it
/// used to stop all of them.
const FORM_POLICY: &str = "default-src * data: blob: 'unsafe-inline'; img-src 'none'; \
                           connect-src 'none'; form-action 'self'; font-src http://caf\u{e9}.example";

/// The page around a frame of another website doesn't learn more of its address than the start.
const AROUND: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><body><script>
        document.addEventListener('securitypolicyviolation', event => {
            if (event.effectiveDirective == 'frame-src') document.title = event.blockedURI;
        });
        const frame = document.createElement('iframe');
        frame.src = `http://127.0.0.1:${location.hash.slice(1)}/secret/token`;
        document.body.append(frame);
    </script>";

/// Most scripts write the date like this when someone signs out.
const SIGN_OUT: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script>
        document.cookie = 'session=mine';
        const before = document.cookie;
        document.cookie = `session=; expires=${new Date(0)}`;
        document.title = `before: ${before}, after: ${document.cookie}`;
    </script>";

/// A worker like this one lives for as long as its process.
const SHARED: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script>
        const code = 'onconnect = event => event.ports[0].postMessage(`the worker runs`);';
        const place = URL.createObjectURL(new Blob([code], { type: 'text/javascript' }));
        const worker = new SharedWorker(place);
        worker.port.onmessage = event => { document.title = event.data; };
    </script>";

/// A form for one website. The address behind it first sends everyone on without what the form said,
/// and then on to another website.
const SEND: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><body><script>
        const form = document.createElement('form');
        Object.assign(form, { method: 'post', action: `/moved?${location.hash.slice(1)}` });
        form.innerHTML = '<input name=password value=mine>';
        document.body.append(form);
        form.submit();
    </script>";

/// Shows a frame that may do less than others. It walks through some pages and then back to its first
/// one, which Servo has forgotten by then.
const LIMITS: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,>
    <iframe sandbox='allow-scripts allow-same-origin' src=/step?0></iframe><script>
        const seen = [];
        onmessage = event => {
            seen.push(event.data);
            const shown = seen.filter(event => event == 'shown').length;
            if (shown > 7) document.title = `${shown} pages, ${seen.length - shown} limited`;
        };
        setTimeout(() => { document.title = `only ${seen.join()}`; }, 10000);
    </script>";
const STEP: &str = "<!DOCTYPE html><script>
        try { document.domain = location.hostname; } catch { parent.postMessage('limited', '*'); }
        parent.postMessage('shown', '*');
        const step = Number(location.search.slice(1));
        const go = () => {
            if (step < 6) location.href = `/step?${step + 1}`;
            else history.go(-6);
        };
        onload = () => setTimeout(go, 50);
    </script>";

/// A frame like that may also lead the tab somewhere else. What is there has no limits.
const LEADS: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,>
    <iframe sandbox='allow-scripts allow-same-origin allow-top-navigation' src=/leader></iframe>";
const LEADER: &str = "<!DOCTYPE html><a href=/free target=_top>On</a>
    <script>document.querySelector('a').click();</script>";
const FREE: &str = "<title>free</title>";

/// The HTML parser asks for these before it has got to their elements, and the elements may use what
/// it got. The files are on another website, which only says who may read them to whoever says where
/// they come from, as many file hosts do.
const AHEAD: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script></script>
    <script type=module crossorigin src=http://localhost:PORT/ahead-module></script>
    <script type=module src=http://localhost:PORT/ahead-second-module></script>
    <link rel=stylesheet crossorigin href=http://localhost:PORT/ahead-sheet><body><script>
        onload = () => setTimeout(() => {
            document.title = `${window.first} ${window.second} ${getComputedStyle(document.body).color}`;
        }, 100);
    </script>";

/// Everything that anyone was asked for.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let website = serve(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
    let mut others =
        BAD_PORTS.into_iter().map(|port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)));
    let other = serve(others.find_map(Result::ok).expect("one of these ports is free"));
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let rules = Arc::new(|_: &Request| Verdict::Allow);
    let engine = Engine::start(Box::new(Waker(sender)), folder.path(), rules);
    let size = PhysicalSize::new(400, 300);
    let title_of = |path: &str| {
        let surface = Surface::offscreen(size).unwrap();
        let page = engine.open(website.join(path).unwrap(), &surface, 1.0);
        page.resize(size);
        page.show();
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < TIME_LIMIT, "{path} never finishes");
            engine.work();
            if page.take_events().iter().any(|event| matches!(event, PageEvent::NewFrame)) {
                page.paint();
            }
            if let Some(title) = page.title().filter(|title| !title.is_empty() && title != "none") {
                return title;
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    let secrets = || {
        let asked = ASKED.lock().unwrap();
        asked.iter().filter(|path| path.contains("secret")).cloned().collect::<Vec<_>>()
    };
    assert_eq!(title_of("/hacked"), "tried all");
    assert_eq!(secrets(), [""; 0]);
    println!("test what_a_website_forbids_its_page_is_never_sent ... ok");
    assert_eq!(title_of(&format!("/rude#{}", other.port().unwrap())), "refused");
    assert_eq!(secrets(), [""; 0]);
    println!("test a_page_cant_talk_to_other_programs ... ok");
    let elsewhere = serve(TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap());
    let title = title_of(&format!("/forms#{}", elsewhere.port().unwrap()));
    assert_eq!(secrets(), [""; 0]);
    assert_eq!(title, "refused 4");
    assert!(ASKED.lock().unwrap().iter().any(|path| path == "/allowed"));
    println!("test forms_and_pages_from_no_website_keep_to_the_rules_of_the_page ... ok");
    let origin = elsewhere.as_str().trim_end_matches('/');
    assert_eq!(title_of(&format!("/around#{}", elsewhere.port().unwrap())), origin);
    assert_eq!(secrets(), [""; 0]);
    println!("test a_page_doesnt_learn_the_address_of_a_frame ... ok");
    assert_eq!(title_of("/sign-out"), "before: session=mine, after:");
    println!("test a_script_can_delete_a_cookie ... ok");
    assert_eq!(title_of("/ahead"), "true true rgb(0, 128, 0)");
    let asked = ASKED.lock().unwrap().clone();
    assert!(!asked.iter().any(|path| path.ends_with("without an origin")), "{asked:?}");
    println!("test a_file_fetched_ahead_is_asked_for_as_its_element_would ... ok");
    let port = elsewhere.port().unwrap();
    for host in ["127.0.0.1", "localhost"] {
        assert_eq!(title_of(&format!("/send#{host}:{port}")), "asked with GET");
    }
    println!("test what_a_form_sends_stays_where_it_was_sent ... ok");
    assert_eq!(title_of("/limits"), "8 pages, 8 limited");
    println!("test a_frame_keeps_its_limits ... ok");
    assert_eq!(title_of("/leads"), "free");
    println!("test the_limits_of_a_frame_are_not_those_of_the_tab ... ok");
    // The page closes, and everybody waited for its worker.
    assert_eq!(title_of("/shared"), "the worker runs");
    let start = Instant::now();
    assert_eq!(title_of("/hacked"), "tried all");
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    println!("test a_shared_worker_holds_nobody_up ... ok");
}

/// Starts a website and returns its address.
fn serve(listener: TcpListener) -> Url {
    let port = listener.local_addr().unwrap().port();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or_default();
            ASKED.lock().unwrap().push(path.to_owned());
            if path.starts_with("/ahead-") {
                let origin = request.iter().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    name.eq_ignore_ascii_case("origin").then_some(value)
                });
                let allow = match origin {
                    Some(origin) => format!("Access-Control-Allow-Origin: {origin}\r\n"),
                    None => {
                        ASKED.lock().unwrap().push(format!("{path} without an origin"));
                        String::new()
                    }
                };
                let (kind, body) = match path {
                    "/ahead-module" => ("text/javascript", "window.first = true;"),
                    "/ahead-second-module" => ("text/javascript", "window.second = true;"),
                    _ => ("text/css", "body { color: rgb(0, 128, 0) }"),
                };
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
                     Cache-Control: max-age=3600\r\n{allow}Connection: close\r\n\r\n{body}"
                );
                continue;
            }
            let method =
                request.first().and_then(|line| line.split(' ').next()).unwrap_or_default();
            let arrived = format!("<title>asked with {method}</title>");
            let ahead = AHEAD.replace("PORT", &port.to_string());
            let (body, policy) = match path {
                "/ahead" => (ahead.as_str(), "default-src * 'unsafe-inline'"),
                "/hacked" => (HACKED, POLICY),
                "/rude" => (RUDE, "default-src * 'unsafe-inline'"),
                "/forms" => (FORMS, FORM_POLICY),
                "/around" => (AROUND, "default-src 'unsafe-inline'; frame-src 'self'"),
                "/sign-out" => (SIGN_OUT, "default-src 'unsafe-inline'"),
                "/send" => (SEND, "default-src * 'unsafe-inline'"),
                "/arrived" => (arrived.as_str(), "default-src 'none'"),
                "/shared" => (SHARED, "default-src blob: 'unsafe-inline'"),
                "/limits" => (LIMITS, "default-src 'self' 'unsafe-inline'"),
                "/leads" => (LEADS, "default-src 'self' 'unsafe-inline'"),
                "/leader" => (LEADER, "default-src 'self' 'unsafe-inline'"),
                // Nobody in a tab with limits could want this.
                "/free" => (FREE, "default-src 'none'\r\nCross-Origin-Opener-Policy: same-origin"),
                path if path.starts_with("/step") => (STEP, "default-src * 'unsafe-inline'"),
                _ => ("", "default-src 'none'"),
            };
            let status = match path.split_once('?') {
                Some(("/onward", port)) => {
                    let port = port.trim_start_matches("port=");
                    format!("307 On\r\nLocation: http://127.0.0.1:{port}/secret/onward")
                }
                Some(("/moved", to)) => format!("303 On\r\nLocation: /moved-again?{to}"),
                Some(("/moved-again", to)) => format!("307 On\r\nLocation: http://{to}/arrived"),
                _ => "200 OK".to_owned(),
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Content-Security-Policy: {policy}\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    Url::parse(&address).unwrap()
}

#[derive(Clone)]
struct Waker(SyncSender<()>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.try_send(());
    }
}
