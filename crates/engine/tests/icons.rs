//! Opens websites whose icon is an SVG, and looks at the icon that arrives.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, ICON_SIZE, Page, PageEvent, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Servo draws an icon as large as this picture, and a page needs its own one too.
const WITH_ICON: &str = "<body style='margin: 0'><link rel=icon href=/green>
    <img src=/blue style='display: block; width: 250px; height: 250px'>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let address = serve();
    let temporary = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        temporary.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let open = |path: &str| {
        let page = engine.open(Url::parse(&format!("{address}{path}")).unwrap(), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    let work = |what: &str, start: Instant| {
        assert!(start.elapsed() < TIME_LIMIT, "there is no {what}");
        engine.work();
        let _ = wakeups.recv_timeout(Duration::from_millis(16));
    };
    let icon_of = |page: &Page| {
        let start = Instant::now();
        loop {
            let icons = page.take_events().into_iter().filter_map(|event| match event {
                PageEvent::Icon { icon, .. } => icon,
                _ => None,
            });
            if let Some(icon) = icons.last() {
                return icon;
            }
            work("icon", start);
        }
    };

    let page = open("");
    assert_eq!(icon_of(&page), GREEN.repeat(ICON_SIZE * ICON_SIZE));
    println!("test an_icon_can_be_an_svg ... ok");

    let start = Instant::now();
    loop {
        let later = page.picture((1280, 800));
        let picture = loop {
            page.paint();
            if let Some(picture) = later.take() {
                break image::load_from_memory(&picture.unwrap().file).unwrap().into_rgba8();
            }
            work("picture", start);
        };
        // The picture is there once the page has drawn itself again.
        if picture.get_pixel(125, 125).0 == BLUE && picture.get_pixel(249, 249).0 == BLUE {
            break;
        }
    }
    println!("test a_picture_as_large_as_an_icon_shows ... ok");

    assert_eq!(icon_of(&open("bare")), BLUE.repeat(ICON_SIZE * ICON_SIZE));
    println!("test a_page_that_names_no_icon_gets_the_one_of_its_website ... ok");
}

/// Starts a website and returns its address.
fn serve() -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or_default();
            let filled = |color: &str| {
                let size = "width='24' height='24'";
                let svg = "xmlns='http://www.w3.org/2000/svg'";
                let body = format!("<svg {svg} {size}><rect {size} fill='{color}'/></svg>");
                ("image/svg+xml", body)
            };
            let (kind, body) = match path {
                "/green" => filled("green"),
                "/blue" | "/favicon.ico" => filled("blue"),
                "/" => ("text/html", WITH_ICON.to_owned()),
                _ => ("text/html", "<p>No icon here.".to_owned()),
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
        }
    });
    address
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
