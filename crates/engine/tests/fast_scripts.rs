//! Allows faster scripts on one site and looks at which pages really get them.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// Runs machine code that the browser makes from WebAssembly: a function that adds two numbers.
/// Then it tells the page around it, if there is one.
const SCRIPT: &str = "
    let answer = 'slow';
    if (window.WebAssembly) {
        const add = new Uint8Array([
            0, 97, 115, 109, 1, 0, 0, 0, 1, 7, 1, 96, 2, 127, 127, 1, 127, 3, 2, 1, 0,
            7, 7, 1, 3, 97, 100, 100, 0, 0, 10, 9, 1, 7, 0, 32, 0, 32, 1, 106, 11]);
        const { exports } = new WebAssembly.Instance(new WebAssembly.Module(add));
        // Often enough for the JIT to take over.
        let sum = 0;
        for (let i = 0; i < 3e6; i++) sum = exports.add(sum, 2);
        answer = sum === 6e6 ? 'fast' : 'wrong';
    }
    if (parent !== window) parent.postMessage(answer, '*');
    else if (!document.querySelector('iframe')) document.title = answer;
    else onmessage = event => document.title = answer + ' around ' + event.data;";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            // `/localhost` has a page of localhost in it.
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
            let frame = match path.strip_prefix('/') {
                None | Some("") => String::new(),
                Some(host) => format!("<iframe src='http://{host}:{port}/'></iframe>"),
            };
            let body = format!("<body>{frame}<script>{SCRIPT}</script>");
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
        }
    });

    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let open = |address: &str| {
        let url = Url::parse(&format!("http://{address}")).unwrap();
        let page = engine.open(url, &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    // Waits until the script of the page has given it this title.
    let wait_for = |page: &Page, title: &str| {
        let end = Instant::now() + TIME_LIMIT;
        while page.title().as_deref() != Some(title) {
            assert!(Instant::now() < end, "expected {title:?} and not {:?}", page.title());
            engine.work();
            page.take_events();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };

    let (fast, other) = (format!("localhost:{port}"), format!("127.0.0.1:{port}"));
    wait_for(&open(&fast), "slow");
    engine.allow_fast_scripts(["localhost"]);
    let page = open(&fast);
    wait_for(&page, "fast");
    wait_for(&open(&other), "slow");
    // The site is trusted in its own tab, and only itself.
    wait_for(&open(&format!("{fast}/localhost")), "fast around fast");
    wait_for(&open(&format!("{fast}/127.0.0.1")), "fast around slow");
    wait_for(&open(&format!("{other}/localhost")), "slow around slow");
    // Loading a page again is enough to take it back.
    let second = Url::parse(&format!("http://{fast}/127.0.0.1")).unwrap();
    page.load(second);
    wait_for(&page, "fast around slow");
    engine.allow_fast_scripts([]);
    page.reload();
    wait_for(&page, "slow around slow");
    // Going back must not bring back the process that had it.
    page.go_back();
    wait_for(&page, "slow");
    println!("test only_the_allowed_site_gets_fast_scripts ... ok");

    // A check gets WebAssembly inside a website that may have it, but not in a tab of its own.
    let around = format!("{fast}/127.0.0.1");
    engine.allow_checks(true, &[], &["127.0.0.1"]);
    wait_for(&open(&around), "slow around fast");
    wait_for(&open(&other), "slow");
    wait_for(&open(&format!("{other}/localhost")), "slow around slow");
    // Someone who turned fast scripts off for the website turned them off for its check, too.
    engine.allow_checks(true, &["localhost".to_owned()], &["127.0.0.1"]);
    wait_for(&open(&around), "slow around slow");
    engine.allow_checks(false, &[], &["127.0.0.1"]);
    wait_for(&open(&around), "slow around slow");
    println!("test a_check_inside_a_website_gets_web_assembly ... ok");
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
