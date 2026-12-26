//! Looks for text in a page and checks what the page then selects.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Found, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// The title tells what is selected, and whether that is in sight. The last text changes as soon as
/// something in it is selected, and another "news" comes after the first one was. The frame is part
/// of the same website.
const PAGE: &str =
    "<!DOCTYPE html><title>start</title><body style='margin: 0; font: 16px/20px monospace'>
    <p>Say <b>hel</b>lo   World to the world.</p><p hidden>hidden world</p>
    <script>const world = 1</script><textarea>world</textarea>
    <p id=long></p><div style='height: 3000px'></div>
    <div style='height: 100px; overflow: auto'><div style='height: 900px'></div>deep down</div>
    <div style='height: 3000px'></div><p id=changing>The first text</p><p id=news>news</p>
    <div style='height: 3000px'></div><iframe srcdoc=\"<div style='height: 900px'></div>
        <p>part of a frame</p><script>
            document.onselectionchange = () => {
                if (!getSelection().rangeCount) return;
                const { top, bottom } = document.querySelector('p').getBoundingClientRect();
                const frame = frameElement.getBoundingClientRect();
                const isShown = top < innerHeight && bottom > 0
                    && frame.top + top < parent.innerHeight && frame.top + bottom > 0;
                parent.document.title = `${getSelection()} ${isShown}`;
            };
        </script>\"></iframe>
    <script>
        long.textContent = 'many words '.repeat(3000) + 'needle' + ' more words'.repeat(3000);
        document.addEventListener('selectionchange', () => {
            const node = getSelection().anchorNode;
            if (!node || node === changing) return;
            if (node.parentElement === news && !news.nextElementSibling.id)
                news.insertAdjacentHTML('afterend', '<p id=more>news</p>');
            if (node.parentElement === changing) {
                document.title = changing.textContent;
                changing.textContent = `Now ${document.title}`;
                return;
            }
            const { top, bottom } = node.parentElement.getBoundingClientRect();
            document.title = `${getSelection()} ${top < innerHeight && bottom > 0}`;
        });
    </script>";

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
            lines.take_while(|line| !line.is_empty()).for_each(drop);
            let length = PAGE.len() + 2000;
            // The search starts as soon as there is a title, so before there is any text. Servo
            // shows nothing before it has 1,024 bytes.
            let space = " ".repeat(2000);
            let (title, text) = PAGE.split_at(PAGE.find("<p>Say").unwrap());
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{title}{space}"
            );
            thread::sleep(Duration::from_millis(500));
            let _ = stream.write_all(text.as_bytes());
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
    let page =
        engine.open(Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap(), &surface, 1.0);
    page.resize(SIZE);
    page.show();
    let wait_until = |what: &str, done: &dyn Fn() -> bool| {
        let end = Instant::now() + TIME_LIMIT;
        while !done() {
            assert!(Instant::now() < end, "{what}: {:?} {:?}", page.found(), page.title());
            engine.work();
            page.take_events();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    wait_until("the page loads", &|| page.title().is_some());
    let expect = |what: &str, current, total, title: &str| {
        let found = Some(Found { current, total });
        wait_until(what, &|| page.found() == found && page.title().as_deref() == Some(title));
    };

    page.find("HELLO world");
    expect("through pieces", 1, 1, "hello World true");
    page.find("world");
    expect("from the same place on", 1, 2, "World true");
    page.find_next(true);
    expect("next", 2, 2, "world true");
    page.find_next(true);
    expect("around the end", 1, 2, "World true");
    page.find_next(false);
    expect("back around the beginning", 2, 2, "world true");
    page.find("needle");
    expect("in a long text", 1, 1, "needle true");
    page.find("deep down");
    expect("in a part that scrolls", 1, 1, "deep down true");
    page.find("nowhere");
    expect("nothing", 0, 0, "deep down true");
    page.find("first text");
    expect("before a change", 1, 1, "The first text");
    page.find_next(true);
    expect("after a change", 1, 1, "Now The first text");
    page.find("of a frame");
    expect("in a frame", 1, 1, "of a frame true");
    page.find("news");
    expect("before more comes", 1, 1, "news true");
    thread::sleep(Duration::from_secs(6));
    page.find_next(true);
    expect("after more came", 2, 2, "news true");
    println!("test finds_text ... ok");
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
