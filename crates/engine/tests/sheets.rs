//! Gives the picture sheets back again and again while a page moves, and looks whether it ever goes
//! blank.

#[path = "../src/settings.rs"]
#[allow(dead_code, unused_imports)]
mod settings;

use std::cell::Cell;
use std::env;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::Url;
use servo::{
    DeviceIntPoint, DeviceIntRect, EventLoopWaker, RenderingContext, ServoBuilder,
    SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate,
};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(800, 600);
const GREEN: [u8; 4] = [0, 128, 0, 255];

/// A new picture of this takes the engine some time, so that something could come in between.
const PAGE: &str = "<body style='margin: 0; background: green'><div id=dot></div><style>
    #dot { position: fixed; top: 0; width: 20px; height: 20px; background: red }
    i { display: inline-block; width: 90px; height: 60px; margin: 25px; background: blue }
    </style><script>
    for (let number = 0; number < 30; number++) {
        const box = document.createElement('i');
        box.style.filter = `blur(${1 + number / 4}px)`;
        document.body.append(box);
        const text = document.createElement('p');
        text.style = `position: absolute; margin: 0; top: ${number * 9}px; font-size: ${20 + number}px`;
        text.textContent = 'The quick brown fox jumps over the lazy dog. 0123456789';
        document.body.append(text);
    }
    let step = 0;
    const move = () => { dot.style.left = `${step++ % 200}px`; requestAnimationFrame(move) };
    move();
    document.title = 'ready';
    </script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let (sender, wakeups) = sync_channel(1);
    let servo = ServoBuilder::default()
        .opts(settings::options())
        .preferences(settings::preferences())
        .event_loop_waker(Box::new(Waker(sender)))
        .build();
    let surface = Rc::new(SoftwareRenderingContext::new(SIZE).unwrap());
    surface.make_current().unwrap();
    let news = Rc::new(News::default());
    let page =
        WebViewBuilder::new(&servo, surface.clone()).url(serve()).delegate(news.clone()).build();
    page.show();

    let corner = DeviceIntPoint::new(SIZE.width as i32 - 5, SIZE.height as i32 - 5);
    let corner = DeviceIntRect::from_origin_and_size(corner, euclid::Size2D::new(1, 1));
    // Draws the page if it has a new picture, and returns the colour of its last corner.
    let draw = |renews: bool| {
        servo.spin_event_loop();
        if !news.has_picture.take() {
            let _ = wakeups.recv_timeout(Duration::from_millis(1));
            return None;
        }
        if renews {
            // The worst moment: this picture is about to be drawn and loses its parts.
            paint::renew_sheets();
            servo.spin_event_loop();
            thread::sleep(Duration::from_millis(5));
        }
        page.paint();
        Some(surface.read_to_image(corner).unwrap().get_pixel(0, 0).0)
    };
    let end = Instant::now() + TIME_LIMIT;
    while page.page_title().as_deref() != Some("ready") || draw(false) != Some(GREEN) {
        assert!(Instant::now() < end, "the page didn't open");
        draw(false);
    }
    let end = Instant::now() + Duration::from_secs(5);
    let mut pictures = 0;
    while Instant::now() < end {
        if let Some(colour) = draw(true) {
            assert_eq!(colour, GREEN, "picture {pictures} is blank");
            pictures += 1;
        }
    }
    assert!(pictures > 10, "the page made only {pictures} pictures");
    println!("test a_page_never_goes_blank ... ok");

    // Whoever asks for a picture gets one only when the painter waits for nothing any more.
    let picture = Rc::new(Cell::new(None));
    let answer = picture.clone();
    page.take_screenshot(None, move |result| answer.set(Some(result.is_ok())));
    let end = Instant::now() + Duration::from_secs(10);
    while picture.get().is_none() {
        assert!(Instant::now() < end, "nobody gets a picture of the page any more");
        draw(false);
    }
    assert_eq!(picture.get(), Some(true));
    println!("test an_agent_still_gets_a_picture ... ok");
}

#[derive(Default)]
struct News {
    has_picture: Cell<bool>,
}

impl WebViewDelegate for News {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.has_picture.set(true);
    }
}

fn serve() -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            lines.take_while(|line| !line.is_empty()).for_each(drop);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
        }
    });
    Url::parse(&address).unwrap()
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
