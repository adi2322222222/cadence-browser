//! Opens websites again and looks at which files the browser still has.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Surface, site_name};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let [one, two] = [serve([127, 0, 0, 1]), serve([127, 0, 0, 2])];

    // Whether a site has to send its file, if someone opens it in a new tab.
    let sends = |(address, requests): &(Url, Receiver<()>)| {
        let page = engine.open(address.clone(), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        let end = Instant::now() + TIME_LIMIT;
        while page.title().as_deref() != Some("ready") {
            assert!(Instant::now() < end, "{address} didn't open: {:?}", page.title());
            engine.work();
            page.take_events();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
        requests.try_iter().count() > 0
    };
    assert!(sends(&one) && sends(&two));
    assert!(!sends(&one) && !sends(&two), "the browser didn't keep the files");
    let open: HashSet<_> = site_name(&one.0).into_iter().collect();
    engine.forget_files_except(&open);
    assert!(!sends(&one), "the file of a site that is still open is gone");
    assert!(sends(&two), "the file of a site that nobody has open is still there");
    println!("test files_go_with_their_website ... ok");
}

/// Starts a website with a file that may be kept, and says whenever someone asks for that file.
fn serve(host: [u8; 4]) -> (Url, Receiver<()>) {
    let listener = TcpListener::bind((Ipv4Addr::from(host), 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (sender, requests) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let is_file = request.first().is_some_and(|line| line.contains("/file.js"));
            let (kind, body) = if is_file {
                sender.send(()).unwrap();
                ("text/javascript\r\nCache-Control: max-age=3600", "document.title = 'ready'")
            } else {
                ("text/html", "<link rel=icon href='data:,'><script src=/file.js></script>")
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
        }
    });
    (Url::parse(&address).unwrap(), requests)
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
