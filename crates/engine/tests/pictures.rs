//! Checks that many large pictures don't fill the memory, and that each one is sharp again when it
//! comes back into view.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(40);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
/// All of them together have 256 MB of pixels.
const PICTURES: usize = 40;
const PICTURE: (u32, u32) = (2000, 800);
/// What this process may need for them. The pictures that it holds take 32 MB of that, and without a
/// graphics card, the ones that were just drawn take some more.
const MOST: u64 = 170 << 20;

/// Scrolls past all pictures and goes back to the first one.
const PAGE: &str = "<!doctype html><style>body { margin: 0 } img { display: block }</style><script>
    for (let n = 0; n < PICTURES; n++) document.write(`<img src='/${n}' width=2000 height=800>`);
    onload = () => {
        let n = 0;
        const go = () => {
            scrollTo(0, 800 * n);
            if (n++ < PICTURES) setTimeout(go, 50);
            else setTimeout(() => { scrollTo(0, 0); document.title = 'back' }, 4000);
        };
        go();
    };
</script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let picture = stripes();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
            let page = PAGE.replace("PICTURES", &PICTURES.to_string());
            let (kind, body) = if path == "/" {
                ("text/html", page.as_bytes())
            } else {
                ("image/png", &picture[..])
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body);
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
    let before = hedgewren_sandbox::own_memory();
    let url = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let page = engine.open(url, &surface, 1.0);
    page.resize(SIZE);
    page.show();

    let end = Instant::now() + TIME_LIMIT;
    let mut is_back = false;
    loop {
        engine.work();
        page.take_events();
        page.paint();
        is_back |= page.title().as_deref() == Some("back");
        if is_back {
            // A stripe is white and the next one black. In the small version, all of them are grey.
            let look = page.look().unwrap();
            let row: Vec<_> = (100..110).map(|x| look.get_pixel(x, 100).0[0]).collect();
            if row.iter().enumerate().all(|(x, light)| *light == if x % 2 == 0 { 255 } else { 0 }) {
                break;
            }
            assert!(Instant::now() < end, "the first picture didn't come back: {row:?}");
        }
        assert!(Instant::now() < end, "the page doesn't get on: {:?}", page.title());
        let _ = wakeups.recv_timeout(Duration::from_millis(5));
    }
    // The ones that were just drawn stay for a moment.
    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        engine.work();
        page.paint();
        let _ = wakeups.recv_timeout(Duration::from_millis(16));
    }
    hedgewren_sandbox::tidy_heap();
    let needed = hedgewren_sandbox::own_memory().saturating_sub(before);
    assert!(needed < MOST, "{} MB for the pictures", needed >> 20);
    println!("test large_pictures_go_and_come_back ... ok ({} MB)", needed >> 20);
}

/// White and black stripes, one pixel wide.
fn stripes() -> Vec<u8> {
    let (width, height) = PICTURE;
    let row = (0..width).map(|x| if x % 2 == 0 { 255 } else { 0 });
    let pixels: Vec<u8> = std::iter::repeat_n(row, height as usize).flatten().collect();
    let mut file = Vec::new();
    let image = image::GrayImage::from_raw(width, height, pixels).unwrap();
    image.write_to(&mut std::io::Cursor::new(&mut file), image::ImageFormat::Png).unwrap();
    file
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
