//! Checks that a hidden tab keeps running loading scripts and timers without stalling.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, Surface};
use winit::dpi::PhysicalSize;

// 20 chained timers would take >= 20s if throttled at Servo's 1000ms background rate.
const TIME_LIMIT: Duration = Duration::from_secs(12);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

const PAGE: &str = "<!doctype html><html><body>
<img src='/slow-img'>
<script>
  let steps = 0;
  function step() {
    steps++;
    if (steps < 20) {
      setTimeout(step, 0);
    } else {
      fetch('/done').then(r => r.text()).then(text => {
        document.title = text;
      });
    }
  }
  step();
</script>
</body></html>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            thread::spawn(move || {
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
                match path {
                    "/slow-img" => {
                        // Keep the page's initial load in progress while the timer chain runs.
                        thread::sleep(Duration::from_secs(2));
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 0\r\n\
                             Connection: close\r\n\r\n"
                        );
                    }
                    "/done" => {
                        let body = "loaded-while-hidden";
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
                             Connection: close\r\n\r\n{body}",
                            body.len()
                        );
                    }
                    _ => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                             Connection: close\r\n\r\n{PAGE}",
                            PAGE.len()
                        );
                    }
                }
            });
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
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let page = engine.open(url, &surface, 1.0);
    page.resize(SIZE);
    // Simulate a tab opened or switched into the background right away.
    page.hide();

    wait_for(&engine, &page, &wakeups, "loaded-while-hidden");
    println!("test hidden_tab_finishes_loading_without_timer_stall ... ok");
}

fn wait_for(engine: &Engine, page: &Page, wakeups: &std::sync::mpsc::Receiver<()>, title: &str) {
    let end = Instant::now() + TIME_LIMIT;
    while page.title().as_deref() != Some(title) {
        assert!(Instant::now() < end, "expected {title:?} and not {:?}", page.title());
        engine.work();
        page.take_events();
        let _ = wakeups.recv_timeout(Duration::from_millis(16));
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
