//! Checks that a tab can sleep, and that it is where it was once someone looks at it again.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, PageEvent, Surface};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// The title says how often the page was loaded, and where it is now.
const LONG: &str = "<!doctype html><body style='height: 5000px'><script>
    const say = () => document.title = `COUNT at ${Math.round(scrollY)}`;
    onscroll = say;
    onload = () => { say(); if (COUNT === 1) scrollTo(0, 1500); };
</script>";
const FORM: &str = "<!doctype html><title>form</title><input value='empty'><script>
    document.querySelector('input').value = 'full';
</script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let loads = count.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
            let page = match path {
                "/long" => {
                    let count = loads.fetch_add(1, Ordering::Relaxed) + 1;
                    LONG.replace("COUNT", &count.to_string())
                }
                "/form" => FORM.to_owned(),
                _ => "<!doctype html><title>start</title>".to_owned(),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{page}",
                page.len()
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
    let url = |path| Url::parse(&format!("http://127.0.0.1:{port}/{path}")).unwrap();
    let page = engine.open(url("start"), &surface, 1.0);
    page.resize(SIZE);
    page.show();
    let test = Test { engine: &engine, wakeups };
    let has_title = |page: &Page, title: &str| {
        test.wait(page, title, |page, _| {
            page.title().as_deref() == Some(title) && !page.is_loading()
        });
    };

    has_title(&page, "start");
    page.load(url("long"));
    has_title(&page, "1 at 1500");
    page.hide();
    page.fall_asleep();
    test.wait(&page, "the page to fall asleep", |_, slept| slept);
    test.rest(&page);
    assert!(page.sleeps() && page.can_go_back());
    assert_eq!(page.address(), Some(url("long")));
    assert_eq!(count.load(Ordering::Relaxed), 1, "a page that sleeps loads nothing");
    page.show();
    has_title(&page, "2 at 1500");
    assert!(!page.sleeps());
    page.go_back();
    has_title(&page, "start");
    println!("test a_tab_that_slept_is_where_it_was ... ok");

    // What the website wrote itself isn't lost, as long as nobody touched the page.
    page.load(url("form"));
    has_title(&page, "form");
    page.hide();
    page.fall_asleep();
    test.wait(&page, "the untouched form to fall asleep", |_, slept| slept);
    page.show();
    has_title(&page, "form");
    println!("test an_untouched_form_falls_asleep ... ok");

    for state in [ElementState::Pressed, ElementState::Released] {
        page.mouse_button(MouseButton::Left, state, (300.0, 200.0));
    }
    page.hide();
    page.fall_asleep();
    test.rest(&page);
    assert!(!page.sleeps(), "what is in the form would be lost");
    println!("test a_filled_form_stays_awake ... ok");
}

struct Test<'a> {
    engine: &'a Engine,
    wakeups: Receiver<()>,
}

impl Test<'_> {
    /// Waits until `is_done` agrees. It also hears whether the page has just fallen asleep.
    fn wait(&self, page: &Page, what: &str, is_done: impl Fn(&Page, bool) -> bool) {
        let end = Instant::now() + TIME_LIMIT;
        while !is_done(page, self.work(page)) {
            assert!(Instant::now() < end, "expected {what} and not {:?}", page.title());
        }
    }

    /// Gives the page a second to do something that it shouldn't.
    fn rest(&self, page: &Page) {
        let end = Instant::now() + Duration::from_secs(1);
        while Instant::now() < end {
            self.work(page);
        }
    }

    fn work(&self, page: &Page) -> bool {
        self.engine.work();
        let events = page.take_events();
        let _ = self.wakeups.recv_timeout(Duration::from_millis(16));
        events.iter().any(|event| matches!(event, PageEvent::FellAsleep))
    }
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
