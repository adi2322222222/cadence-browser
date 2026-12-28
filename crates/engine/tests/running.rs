//! Opens pages that use a lot of memory and looks at whether the browser knows which, and for what.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, channel, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{
    Engine, EventLoopWaker, OwnParts, Page, Parts, Running, Surface, ask_for_parts, running,
};
use hedgewren_sandbox::usage;
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
const MEGABYTE: u64 = 1 << 20;

/// Remembers 120 MB, in a page that also has a page of another website in it.
const LARGE: &str = "<body><script>
    const much = [];
    for (let i = 0; i < 120; i++) much.push(new Uint8Array(1 << 20).fill(i));
    onmessage = () => document.title = 'large';</script>
    <iframe src='http://127.0.0.1:PORT/small'></iframe>";

/// Has 20 000 elements, and one worker.
const LONG: &str = "<body><script>
    for (let i = 0; i < 20000; i++) {
        const line = document.createElement('p');
        line.textContent = 'This is line ' + i;
        document.body.append(line);
    }
    const work = new Blob(['postMessage(1)']);
    const worker = new Worker(URL.createObjectURL(work));
    worker.onmessage = () => document.title = 'long';</script>";

const SMALL: &str = "<body>small<script>
    document.title = 'small';
    if (parent !== window) parent.postMessage('small', '*');</script>";

/// Works without a break once it is there.
const BUSY: &str = "<body><script>
    document.title = 'busy';
    setTimeout(() => { for (;;); }, 300);</script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let port = serve();
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let work = || {
        engine.work();
        let _ = wakeups.recv_timeout(Duration::from_millis(16));
    };
    let open = |name: &str| {
        let url = Url::parse(&format!("http://localhost:{port}/{name}")).unwrap();
        let page = engine.open(url, &surface, 1.0);
        page.resize(SIZE);
        page.show();
        let end = Instant::now() + TIME_LIMIT;
        while page.title().as_deref() != Some(name) {
            assert!(Instant::now() < end, "{name} doesn't load: {:?}", page.title());
            work();
            page.take_events();
        }
        page
    };
    let parts = |process: &Running| -> Option<Parts> {
        let (sender, answer) = channel();
        ask_for_parts(process.number, move |parts| sender.send(parts).unwrap());
        let end = Instant::now() + TIME_LIMIT;
        loop {
            assert!(Instant::now() < end, "no answer from {process:?}");
            work();
            match answer.try_recv() {
                Ok(parts) => return parts,
                Err(_) => continue,
            }
        }
    };

    let small = open("small");
    let small_process = only(&small);
    assert_eq!(small_process.site.as_deref(), Some("localhost"));
    assert!(small_process.fills_tab);
    assert_eq!(small_process.tab_site, "localhost");
    let used = usage(small_process.process).unwrap().memory;
    assert!((MEGABYTE..200 * MEGABYTE).contains(&used), "a small page takes {used}");
    let small_parts = parts(&small_process).unwrap();
    assert!(small_parts.scripts > 0 && small_parts.contents > 0, "{small_parts:?}");
    assert!(small_parts.sum() < used, "{small_parts:?} is more than {used}");
    assert!(!small_parts.is_busy);
    println!("test a_page_says_what_it_uses ... ok");

    let large = open("large");
    let inside: Vec<_> = running().into_iter().filter(|other| large.runs_in(other)).collect();
    assert_eq!(inside.len(), 2, "{inside:?}");
    let own = inside.iter().find(|process| process.fills_tab).unwrap();
    let frame = inside.iter().find(|process| !process.fills_tab).unwrap();
    assert_eq!(frame.site.as_deref(), Some("127.0.0.1"));
    assert_eq!(frame.tab_site, "localhost");
    let more = usage(own.process).unwrap().memory;
    let large_parts = parts(own).unwrap();
    // Right after its start, a page still holds memory that it doesn't need.
    let used = usage(small_process.process).unwrap().memory;
    assert!(more > used + 100 * MEGABYTE, "a large page takes {more}, a small one {used}");
    assert!(large_parts.scripts > 110 * MEGABYTE, "{large_parts:?}");
    assert!(parts(frame).unwrap().scripts < 50 * MEGABYTE);
    // The other tab isn't in this list.
    assert!(!small.runs_in(own) && !large.runs_in(&small_process));
    println!("test each_website_has_its_own_numbers ... ok");

    let long = open("long");
    let long_parts = parts(&only(&long)).unwrap();
    assert!(long_parts.contents > 5 * small_parts.contents + MEGABYTE, "{long_parts:?}");
    assert!(long_parts.layout > MEGABYTE, "{long_parts:?}");
    println!("test texts_count_apart_from_scripts ... ok");

    let busy = open("busy");
    let process = only(&busy);
    let end = Instant::now() + Duration::from_secs(1);
    while Instant::now() < end {
        work();
    }
    let before = usage(process.process).unwrap().work;
    assert_eq!(parts(&process), None);
    // It waits for the first answer, so it doesn't get the question a second time.
    let start = Instant::now();
    assert_eq!(parts(&process), None);
    assert!(start.elapsed() < Duration::from_secs(1));
    let worked = usage(process.process).unwrap().work - before;
    assert!(worked > Duration::from_millis(500), "a busy page works only for {worked:?}");
    println!("test a_busy_page_does_not_hold_up_anyone ... ok");

    let (sender, answer) = channel();
    engine.ask_for_own_parts(move |parts| sender.send(parts).unwrap());
    let end = Instant::now() + TIME_LIMIT;
    let own: OwnParts = loop {
        assert!(Instant::now() < end, "the browser doesn't answer");
        work();
        match answer.recv_timeout(Duration::ZERO) {
            Ok(parts) => break parts,
            Err(RecvTimeoutError::Timeout) => (),
            Err(error) => panic!("the browser doesn't answer: {error}"),
        }
    };
    assert!(own.drawings > 0 && own.lists > 0, "{own:?}");
    println!("test the_browser_says_what_it_uses ... ok");

    drop((small, large, long, busy));
    let end = Instant::now() + TIME_LIMIT;
    while !running().is_empty() {
        assert!(Instant::now() < end, "still there: {:?}", running());
        work();
    }
    println!("test closed_pages_are_gone ... ok");
}

/// The process of a page without parts from elsewhere.
fn only(page: &Page) -> Running {
    let all: Vec<_> = running().into_iter().filter(|process| page.runs_in(process)).collect();
    let [process] = all.as_slice() else { panic!("not one process: {all:?}") };
    process.clone()
}

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
            let body = match path {
                "/large" => LARGE.replace("PORT", &port.to_string()),
                "/long" => LONG.to_owned(),
                "/busy" => BUSY.to_owned(),
                _ => SMALL.to_owned(),
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
        }
    });
    port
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
