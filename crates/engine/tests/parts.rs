//! Opens a page and then leaves the engine alone, like a window that is busy. The parts of the page
//! have to arrive all the same, and the rules have to hold.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, RequestKind, Unwanted, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, PageEvent, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);

/// Scripts run in this order, so everything before the last one had its chance. The first one is no
/// picture, because Servo asks the window for a place for its picture of a broken picture.
const PAGE: &str = "<title>parts</title><link rel=icon href=data:,><script src=/ad></script>
    <script src=/to-ad></script><script src=/script></script>
    <script>fetch('/last')</script>
    <iframe src=/ad-frame onload=\"new Image().src = '/done'\"></iframe>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let (address, paths) = serve();
    let temporary = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let page_address = address.clone();
    let rules = move |request: &Request| {
        // The rules always hear about the page in the tab, on whatever thread they run.
        assert_eq!(request.page.as_ref(), Some(&page_address));
        assert_eq!(request.asked_by_person, request.kind == RequestKind::Page);
        if request.url.path().starts_with("/ad") {
            Verdict::Block(Unwanted::Ad, None)
        } else {
            Verdict::Allow
        }
    };
    let engine = Engine::start(Box::new(Waker(sender)), temporary.path(), Arc::new(rules));
    let size = PhysicalSize::new(400, 300);
    let page = engine.open(address.clone(), &Surface::offscreen(size).unwrap(), 1.0);
    page.resize(size);
    page.show();

    let work_until = |wanted: &str| {
        let start = Instant::now();
        while paths.try_recv().ok().as_deref() != Some(wanted) {
            assert!(start.elapsed() < TIME_LIMIT, "nobody asked for {wanted}");
            engine.work();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    work_until("/");
    // From here on, the window does nothing.
    let mut arrived = Vec::new();
    while arrived.last().is_none_or(|path| path != "/last") {
        let Ok(path) = paths.recv_timeout(TIME_LIMIT) else {
            panic!("the parts wait for the window, only these came: {arrived:?}");
        };
        arrived.push(path);
    }
    arrived.sort();
    // Servo looks for addresses while a page is still arriving, and asks again later.
    arrived.dedup();
    assert_eq!(arrived, ["/last", "/script", "/to-ad"]);
    println!("test the_parts_of_a_page_dont_wait_for_the_window ... ok");

    // Servo itself asks the window before a frame goes somewhere.
    work_until("/done");
    let mut asked: Vec<_> = page
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            PageEvent::Requested { url, blocked, is_page: false } => {
                Some((url.path().to_owned(), blocked.is_some()))
            }
            _ => None,
        })
        .collect();
    asked.sort();
    asked.dedup();
    let asked: Vec<_> = asked.iter().map(|(path, blocked)| (path.as_str(), *blocked)).collect();
    let expected = [
        ("/ad", true),
        ("/ad-frame", true),
        ("/ad.js", true),
        ("/done", false),
        ("/last", false),
        ("/script", false),
        ("/to-ad", false),
    ];
    assert_eq!(asked, expected);
    println!("test the_window_hears_about_all_of_them ... ok");
}

/// Starts a website, and returns its address and the paths that someone asks for.
fn serve() -> (Url, Receiver<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (sender, paths) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or_default();
            let (status, body) = match path {
                "/" => ("200 OK\r\nContent-Type: text/html", PAGE),
                "/to-ad" => ("302 Found\r\nLocation: /ad.js", ""),
                _ => ("200 OK\r\nContent-Type: text/javascript", ""),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sender.send(path.to_owned());
        }
    });
    (Url::parse(&address).unwrap(), paths)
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
