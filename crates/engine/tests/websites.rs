//! Websites use many rules and scripts that the engine didn't know or understood differently. Each page
//! in the folder `websites` measures some of them. The answers here are the ones that Chrome gives.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// The only letter in `weights.ttf` is as wide as its weight, in thousandths of its size: 10 pixels.
const START: &str = "<!DOCTYPE html><html><head><meta charset=utf-8><title>wait</title><style>
        @font-face { font-family: weights; src: url(/weights.ttf); font-weight: 100 900 }
        html { line-height: 20px }
        body { margin: 0; font: 500 20px/20px weights }
        i { display: block; width: 10px }
    </style><script>
        const all = (ids, say) => ids.map(id => say(document.getElementById(id))).join(' ');
        const sizes = (...ids) => all(ids, box => `${box.offsetWidth}x${box.offsetHeight}`) + ' ';
        const boxes = (...ids) => all(ids, box => {
            const { x, y, width, height } = box.getBoundingClientRect();
            return [x, y, width, height].map(Math.round).join(',');
        });
        let test;
    </script></head><body>";
const END: &str = "<b style='position: absolute; visibility: hidden'>A</b><script>
        document.fonts.ready.then(() => test()).then(
            heard => { document.title = `${heard}`; },
            error => { document.title = error; },
        );
    </script>";

/// The name of each page, what is in it, and what Chrome says about it.
const PAGES: [(&str, &str, &str); 10] = [
    ("has", include_str!("websites/has.html"), "400,10,400,20,30,40,400,50,true"),
    ("cut", include_str!("websites/cut.html"), "65x40 65x20 65x20 65x40 65x40 65x20 10x60 120"),
    (
        "grids",
        include_str!("websites/grids.html"),
        "0,0,100,105 110,0,100,105 5,5,10,10 5,39,10,50 5,93,10,7 115,5,10,30 115,39,10,50 115,93,10,7 \
         0,122,10,11 50,122,10,13 50,105,10,17 0,135,10,20 50,135,10,20",
    ),
    (
        "rows",
        include_str!("websites/rows.html"),
        "0,0,70,20 0,0,40,20 50,0,20,20 0,20,90,20 70,20,20,20 26,40,74,40 0,80,50,80 0,80,50,80 \
         0,180,40,70 0,250,40,90 0,340,400,40 0,380,20,50 true",
    ),
    (
        "places",
        include_str!("websites/places.html"),
        "100,0,100,50 0,60,90,40 0,100,60,30 5,105,25,5 3 0,180,84,40 10x60 10x20 400x20 true",
    ),
    (
        "fields",
        include_str!("websites/fields.html"),
        "13x13 13x13 46x26 30x20 58x26 400x44 33x0 10x0 90x20 4px,60,true,true,none",
    ),
    (
        "columns",
        include_str!("websites/columns.html"),
        "0,0,210,60 0,40,70,20 70,0,70,20 140,0,70,20 0,60,210,69 110,60,100,20 0,100,210,9 0,109,100,20 \
         110,109,100,20 110,129,100,20 220,129,100,20 0,169,210,60 110,209,10,20 true 0,0,210,60 \
         140,40,70,20 true 0,0,210,100 105,60,105,20 true 0,0,210,180 0,160,210,20",
    ),
    (
        "moves",
        include_str!("websites/moves.html"),
        "11x22 ,50px,paused,1,10px,idle,50px,1,20px,40px,77px,77px,AbortError,TypeError",
    ),
    (
        "scripts",
        include_str!("websites/scripts.html"),
        "false,true,50x5,12x0,all,load,loaded,true,true,false,loaded,true,40,2,SyntaxError,true,true,1,150x100,true,true",
    ),
    ("parts", include_str!("websites/parts.html"), "7,7,7,0,7,0,7,0"),
];

/// Letters filled with the background, the same letters in black, and glass that turns white to black.
/// Each is 40 pixels wide and 60 high. After an empty place, a drawing that is cut to its left half.
const PAINT: &str = "<!DOCTYPE html><style>
        @font-face { font-family: weights; src: url(/weights.ttf); font-weight: 100 900 }
        body { margin: 0; background: white; display: flex; font: 900 40px/60px weights }
        div { width: 40px; height: 60px }
        #filled { background: linear-gradient(black, black) text; color: transparent }
        #glass { backdrop-filter: invert(1) }
    </style><div id=filled>A</div><div>A</div><div id=glass></div><div></div>
    <svg width=80 height=60 viewBox='0 0 80 60'><g style='clip-path: path(\"M0 0H40V60H0Z\")'>
        <rect width=80 height=60 /></g></svg><script>
        document.fonts.ready.then(() => { document.title = 'ready'; });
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
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
            let page = PAGES.iter().find(|(name, ..)| *name == &path[1..]);
            let (kind, body) = match (path, page) {
                ("/weights.ttf", _) => ("font/ttf", include_bytes!("weights.ttf").to_vec()),
                ("/paint", _) => ("text/html", PAINT.into()),
                (_, Some((_, page, _))) => ("text/html", format!("{START}{page}{END}").into()),
                _ => ("text/plain", b"nothing".to_vec()),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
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
    let open = |path: &str| {
        let address = Url::parse(&format!("http://127.0.0.1:{port}/{path}")).unwrap();
        let page = engine.open(address, &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    // Waits until this is true, and fails with what it says otherwise.
    let wait_until = |page: &Page, is_right: &dyn Fn() -> Result<(), String>| {
        let end = Instant::now() + TIME_LIMIT;
        while let Err(seen) = is_right() {
            assert!(Instant::now() < end, "{seen}");
            engine.work();
            page.take_events();
            // Each time it presents a picture, the one before comes back. So it draws both.
            for _ in 0..2 {
                page.show();
                page.paint();
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };

    for (name, _, wanted) in PAGES {
        let page = open(name);
        wait_until(&page, &|| match page.title().as_deref().unwrap_or("wait") {
            title if title == wanted => Ok(()),
            title => Err(format!("{name}: expected\n{wanted}\nand not\n{title}")),
        });
    }
    println!("test websites_look_as_in_chrome ... ok");

    let page = open("paint");
    wait_until(&page, &|| {
        let seen = page.brightness(10, 5).unwrap_or_default();
        let is_right = matches!(seen[..], [filled, letter, glass, paper, drawing, cut, ..]
            if (filled - letter).abs() < 0.04 && (0.05..0.95).contains(&letter) && glass < 0.04
                && paper > 0.96 && drawing < 0.04 && cut > 0.96);
        is_right.then_some(()).ok_or_else(|| format!("{:?}", seen.get(..6)))
    });
    println!("test backgrounds_fill_letters_and_glass_changes_what_is_behind ... ok");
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
