//! Every computer has to look the same to a website: a drawing comes out the same to the last bit, and
//! only the fonts that every Windows has can be found.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(60);

/// What the drawing comes to on every computer. If a new version of Servo or Vello draws differently,
/// this number changes for everyone at once. Then all test computers have to agree on the new one.
const DRAWING: &str = "5dd1d018";

/// Websites draw something like this and compare it. It has everything in it that can come out
/// different: round edges, colours that run into each other, and colours on top of each other. Letters
/// are missing, because Linux has other fonts.
const PAGE: &str = "<title>drawing</title><link rel=icon href=data:,><script>
    const draw = canvas => {
        [canvas.width, canvas.height] = [320, 160];
        const context = canvas.getContext('2d');
        const colors = (gradient, count) => {
            for (let i = 0; i < count; i++) {
                const [red, green, blue] = [i * 97 % 256, i * 53 % 256, i * 191 % 256];
                const color = `rgba(${red}, ${green}, ${blue}, ${0.4 + i * 0.13})`;
                gradient.addColorStop(i / (count - 1), color);
            }
            return gradient;
        };
        for (let round = 0; round < 12; round++) {
            context.save();
            context.rotate(round * 0.05);
            context.fillStyle = colors(context.createLinearGradient(3, 7, 280 + round, 140), 5);
            context.fillRect(0.5 + round * 9, 30.25, 90, 50.6);
            const [x, y] = [150.3 + round * 7, 75.7];
            context.fillStyle = colors(context.createRadialGradient(x, y, 3, x, y, 41.7), 4);
            context.beginPath();
            context.arc(x, y, 38.1, 0, 2 * Math.PI);
            context.fill();
            context.strokeStyle = `hsl(${round * 31} 80% 50% / 0.7)`;
            context.lineWidth = 0.7 + round * 0.83;
            context.beginPath();
            context.moveTo(10, 10);
            context.bezierCurveTo(50.3, 100.9, 120.1, -33, 301.7, 88.8 + round);
            context.quadraticCurveTo(30, 140, 9 + round, 71);
            context.stroke();
            context.restore();
        }
        context.globalCompositeOperation = 'multiply';
        ['magenta', 'cyan', 'yellow'].forEach((color, i) => {
            context.fillStyle = color;
            context.beginPath();
            context.ellipse(200 + 25 * i, 80 + 9 * i, 40.3, 27.9, i, 0, 6.1);
            context.fill();
        });
        let number = 0x811C9DC5;
        for (const byte of context.getImageData(0, 0, 320, 160).data) {
            number = Math.imul(number ^ byte, 0x01000193) >>> 0;
        }
        return number.toString(16);
    };
    const width = font => {
        const context = document.createElement('canvas').getContext('2d');
        context.font = `40px ${font}`;
        return context.measureText('mmmMMMwwwlli10').width;
    };
    // A name that nobody has leads to the font behind it.
    const plain = ['serif', 'monospace'].map(width);
    const has = name => ['serif', 'monospace'].some((other, i) =>
        width(`\"${name}\", ${other}`) !== plain[i]);
    const drawing = draw(document.createElement('canvas'));
    const fonts = FONTS.filter(has);
    fetch('/seen/' + encodeURIComponent(JSON.stringify([drawing, fonts])));
</script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let fonts = fonts();
    let (address, seen) = serve(PAGE.replace("FONTS", &serde_json::to_string(&fonts).unwrap()));
    let temporary = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let rules = |_: &Request| Verdict::Allow;
    let engine = Engine::start(Box::new(Waker(sender)), temporary.path(), Arc::new(rules));
    let size = PhysicalSize::new(400, 300);
    let page = engine.open(address, &Surface::offscreen(size).unwrap(), 1.0);
    page.resize(size);
    page.show();
    let start = Instant::now();
    let seen = loop {
        if let Ok(seen) = seen.try_recv() {
            break seen;
        }
        assert!(start.elapsed() < TIME_LIMIT, "the page didn't say what it sees");
        engine.work();
        let _ = wakeups.recv_timeout(Duration::from_millis(16));
    };
    let (drawing, found): (String, Vec<String>) = serde_json::from_str(&seen).unwrap();

    assert_eq!(drawing, DRAWING);
    println!("test a_drawing_is_the_same_on_every_computer ... ok");

    let (everywhere, special): (Vec<_>, Vec<_>) =
        found.iter().partition(|font| hedgewren_typeface::is_everywhere(font));
    println!("of {} fonts, the page finds {everywhere:?}", fonts.len());
    assert!(special.is_empty(), "{special:?}");
    if cfg!(windows) {
        for font in ["Georgia", "Segoe UI", "Verdana"] {
            assert!(found.iter().any(|found| found == font), "{font} is missing");
        }
    }
    println!("test a_page_finds_only_fonts_that_everyone_has ... ok");
}

/// All fonts of this computer.
#[cfg(windows)]
fn fonts() -> Vec<String> {
    let fonts = dwrote::FontCollection::system();
    fonts.families_iter().filter_map(|family| family.family_name().ok()).collect()
}

/// Hedgewren runs on Linux only for tests.
#[cfg(not(windows))]
fn fonts() -> Vec<String> {
    Vec::new()
}

/// Starts a website. Returns its address and what the page there saw.
fn serve(page: String) -> (Url, Receiver<String>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let (sender, seen) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or_default();
            if let Some(what) = path.strip_prefix("/seen/") {
                let what = Url::parse(&format!("http://localhost/?{what}")).unwrap();
                let (what, _) = what.query_pairs().next().unwrap();
                let _ = sender.send(what.into_owned());
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{page}",
                page.len()
            );
        }
    });
    (Url::parse(&address).unwrap(), seen)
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
