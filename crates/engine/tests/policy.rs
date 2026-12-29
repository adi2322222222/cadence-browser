//! The rules of the browser can forbid a page or a frame something, whatever its website says.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Judge, Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, PageEvent, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);

/// Says in its title which scripts ran: its own, and the ones of the frames.
const PAGE: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script>
        const heard = ['page'];
        onmessage = event => heard.push(event.data);
        onload = () => setTimeout(() => { document.title = heard.sort().join(' '); }, 300);
    </script><iframe src=/open></iframe><iframe src=/shut></iframe>";
const FRAME: &str = "<!DOCTYPE html><script>parent.postMessage(location.pathname, '*')</script>";
/// Tells on whoever breaks it. Both websites and rules can write this into a policy.
const TELLS: &str = "script-src 'none'; report-uri";

struct Rules;

impl Judge for Rules {
    fn judge(&self, _: &Request) -> Verdict {
        Verdict::Allow
    }

    fn policy(&self, request: &Request) -> Option<String> {
        assert!(request.page.as_ref().is_some_and(|page| page.path().starts_with("/page")));
        match request.url.path() {
            "/shut" | "/page-without-scripts" => Some("script-src 'none'".to_owned()),
            "/page-that-is-told-on" => Some(format!("{TELLS} /told-by-the-rules")),
            _ => None,
        }
    }
}

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let (address, told) = serve();
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(Box::new(Waker(sender)), folder.path(), Arc::new(Rules));
    let size = PhysicalSize::new(400, 300);
    let title_of = |path: &str| {
        let surface = Surface::offscreen(size).unwrap();
        let page = engine.open(address.join(path).unwrap(), &surface, 1.0);
        page.resize(size);
        page.show();
        let (start, mut loaded) = (Instant::now(), None);
        loop {
            assert!(start.elapsed() < TIME_LIMIT, "{path} never loads");
            engine.work();
            for event in page.take_events() {
                match event {
                    PageEvent::NewFrame => _ = page.paint(),
                    PageEvent::Loaded => loaded = loaded.or_else(|| Some(Instant::now())),
                    _ => {}
                }
            }
            if loaded.is_some_and(|loaded| loaded.elapsed() > Duration::from_secs(1)) {
                return page.title().unwrap_or_default();
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    assert_eq!(title_of("/page"), "/open page");
    println!("test a_frame_keeps_to_the_policy_that_it_got ... ok");
    assert_eq!(title_of("/page-without-scripts"), "none");
    println!("test a_page_keeps_to_the_policy_that_it_got ... ok");
    // The website may hear what its own policy stopped. Whoever wrote the rules may not.
    assert_eq!(title_of("/page-that-is-told-on"), "none");
    let told: Vec<_> = told.try_iter().collect();
    assert_eq!(told, ["/told-by-the-website"]);
    println!("test the_rules_tell_nobody_what_they_stopped ... ok");
}

/// Starts a website. Its own policy allows everything, except on one page. Returns its address, and
/// where the reports arrive that browsers send about a policy.
fn serve() -> (Url, Receiver<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (sender, told): (Sender<String>, _) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let first = request.first().cloned().unwrap_or_default();
            let path = first.split(' ').nth(1).unwrap_or_default();
            if first.starts_with("POST ") {
                let _ = sender.send(path.to_owned());
            }
            let policy = match path {
                "/page-that-is-told-on" => format!("{TELLS} /told-by-the-website"),
                _ => "script-src * 'unsafe-inline'".to_owned(),
            };
            let body = if path.starts_with("/page") { PAGE } else { FRAME };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Content-Security-Policy: {policy}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
        }
    });
    (Url::parse(&address).unwrap(), told)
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
