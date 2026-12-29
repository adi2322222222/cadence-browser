//! The way from one page to the next. It can lead over other websites and back, as it does when someone
//! signs in, and the latest address that a tab is told is the one that it opens.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, PageEvent, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
/// How long a slow website thinks about its answer.
const SLOW: Duration = Duration::from_secs(5);

/// Goes to the addresses after the `#`, one after another, and doesn't wait for them.
const START: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script>
        const addresses = decodeURIComponent(location.hash.slice(1)).split(' ');
        const next = () => {
            location.href = addresses.shift();
            if (addresses.length) setTimeout(next, 100);
        };
        onload = () => setTimeout(next, 50);
    </script>";
const PAGE: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,><script>
        document.title = `${location.hostname} ${location.search.slice(1)}`;
    </script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let rules = Arc::new(|_: &Request| Verdict::Allow);
    let engine = Engine::start(Box::new(Waker(sender)), folder.path(), rules);
    let surface = Surface::offscreen(SIZE).unwrap();
    let open = |address: &str| {
        let page = engine.open(Url::parse(address).unwrap(), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    let shop = serve([127, 0, 0, 1]);
    let bank = serve([127, 0, 0, 2]);

    // From the second round on, both websites have a process already.
    let page = open(&format!("{shop}page?first"));
    wait(&engine, &wakeups, &page, "127.0.0.1 first");
    for round in 0..4 {
        for (there, back) in [(&shop, &bank), (&bank, &shop)] {
            let way = format!("{there}lead?{back}lead?{there}page?{round}");
            page.load(Url::parse(&format!("{back}start#{way}")).unwrap());
            let host = Url::parse(there).unwrap().host_str().unwrap().to_owned();
            wait(&engine, &wakeups, &page, &format!("{host} {round}"));
        }
    }
    println!("test a_way_can_lead_to_another_website_and_back ... ok");

    for website in [&shop, &bank] {
        let start = Instant::now();
        page.load(Url::parse(&format!("{shop}start#{website}slow%20{website}page?quick")).unwrap());
        let host = Url::parse(website).unwrap().host_str().unwrap().to_owned();
        wait(&engine, &wakeups, &page, &format!("{host} quick"));
        assert!(start.elapsed() < SLOW, "it waited for the slow one");
    }
    println!("test a_page_can_change_its_mind ... ok");

    page.load(Url::parse(&format!("{shop}slow")).unwrap());
    let start = Instant::now();
    page.load(Url::parse(&format!("{bank}page?typed")).unwrap());
    wait(&engine, &wakeups, &page, "127.0.0.2 typed");
    assert!(start.elapsed() < SLOW, "it waited for the slow one");
    let page = open(&format!("{shop}slow"));
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        work(&engine, &wakeups, &page);
    }
    page.load(Url::parse(&format!("{bank}page?typed")).unwrap());
    wait(&engine, &wakeups, &page, "127.0.0.2 typed");
    println!("test a_person_can_change_their_mind ... ok");
}

fn wait(engine: &Engine, wakeups: &Receiver<()>, page: &Page, title: &str) {
    let end = Instant::now() + TIME_LIMIT;
    while page.title().as_deref() != Some(title) {
        assert!(Instant::now() < end, "{title}: {:?}, {:?}", page.address(), page.title());
        work(engine, wakeups, page);
    }
}

fn work(engine: &Engine, wakeups: &Receiver<()>, page: &Page) {
    engine.work();
    if page.take_events().iter().any(|event| matches!(event, PageEvent::NewFrame)) {
        page.paint();
    }
    let _ = wakeups.recv_timeout(Duration::from_millis(16));
}

/// Starts a website and returns its address.
fn serve(address: [u8; 4]) -> String {
    let listener = TcpListener::bind((Ipv4Addr::from(address), 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            thread::spawn(|| answer(stream.unwrap()));
        }
    });
    address
}

fn answer(mut stream: TcpStream) {
    let lines = BufReader::new(&stream).lines().map_while(Result::ok);
    let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
    let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or_default();
    let (path, rest) = path.split_once('?').unwrap_or((path, ""));
    let (status, body) = match path {
        "/lead" => (format!("302 On\r\nLocation: {rest}"), ""),
        "/start" => ("200 OK".to_owned(), START),
        "/slow" => {
            thread::sleep(SLOW);
            ("200 OK".to_owned(), "<title>slow</title>")
        }
        _ => ("200 OK".to_owned(), PAGE),
    };
    // Nobody may be there any more.
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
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
