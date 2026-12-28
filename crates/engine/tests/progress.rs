//! What a page hears while files arrive or leave. Tests of the connection's speed count these bytes.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(30);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
/// More than what fits between the page and the server.
const LARGE: usize = 24_000_000;

/// The server stops in the middle until the page has heard about the first half.
const UPLOAD: &str = "<!DOCTYPE html><script>
        const bytes = new Uint8Array(24e6).map((_, place) => place % 251);
        const send = (address, body) => new Promise(done => {
            const request = new XMLHttpRequest();
            let heard = 0, last = 0, isInOrder = true;
            request.upload.onprogress = ({ loaded, total }) => {
                isInOrder &&= loaded >= last && total === 24e6;
                last = loaded;
                if (!heard++ && address === '/half') fetch('/heard');
            };
            request.onload = () => done([request.responseText, heard > 0, isInOrder, last]);
            request.onerror = () => done('error');
            request.open('POST', address);
            request.send(body);
        });
        (async () => {
            const answers = [await send('/half', new Blob([bytes])), await send('/moved', bytes)];
            const early = await fetch('/early', { method: 'POST', body: bytes });
            const empty = await fetch('/whole', { method: 'POST', body: '' });
            document.title = [...answers, early.status, await empty.text()].join();
        })();
    </script>";

/// Counts how often the page is told about a large file. The second file comes in two parts, and the
/// rest of it only once the page has heard about the second part.
const DOWNLOAD: &str = "<!DOCTYPE html><script>
        const large = new XMLHttpRequest();
        let events = 0, last = 0;
        const start = performance.now();
        large.responseType = 'arraybuffer';
        large.onprogress = event => { events++; last = event.loaded; };
        large.onload = () => {
            const most = (performance.now() - start) / 50 + 2;
            const isWhole = large.response.byteLength === 24e6 && last === 24e6;
            const parts = new XMLHttpRequest();
            let hasAsked = false;
            parts.onreadystatechange = () => {
                if (parts.responseText === 'ab' && !hasAsked) {
                    hasAsked = true;
                    fetch('/heard');
                }
            };
            parts.onload = () => {
                document.title = [isWhole, events <= most, parts.responseText].join();
            };
            parts.open('GET', '/parts');
            parts.send();
        };
        large.open('GET', '/large');
        large.send();
    </script>";

const FORM: &str =
    "<!DOCTYPE html><form method=post action=/pass><input name=owl value=barn></form>
    <script>document.forms[0].submit()</script>";

/// How many bytes of the body were right. The first ones are in `reader` already.
fn count(reader: &mut impl Read, most: usize, from: usize) -> usize {
    let mut part = vec![0; 1 << 16];
    let mut seen = 0;
    while seen < most {
        let room = part.len().min(most - seen);
        let Ok(length @ 1..) = reader.read(&mut part[..room]) else { break };
        let is_right =
            |(place, byte): (usize, &u8)| usize::from(*byte) == (from + seen + place) % 251;
        assert!(part[..length].iter().enumerate().all(is_right), "the body is mixed up");
        seen += length;
    }
    seen
}

fn answer(mut stream: &TcpStream, status: &str, body: &[u8]) {
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(body);
}

fn serve(stream: &TcpStream, tell: &SyncSender<()>, heard: &Mutex<Receiver<()>>) {
    let mut reader = BufReader::new(stream);
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        lines.push(line.to_ascii_lowercase());
    }
    let path = lines.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
    let length = lines.iter().find_map(|line| line.strip_prefix("content-length: "));
    let length: usize = length.map_or(0, |length| length.trim().parse().unwrap());
    let wait = || heard.lock().unwrap().recv_timeout(TIME_LIMIT).is_ok();
    match path {
        "/upload" => answer(stream, "200 OK", UPLOAD.as_bytes()),
        "/download" => answer(stream, "200 OK", DOWNLOAD.as_bytes()),
        "/form" => answer(stream, "200 OK", FORM.as_bytes()),
        "/pass" => answer(stream, "307 Moved\r\nLocation: /arrive", b""),
        "/arrive" => {
            let mut form = String::new();
            let _ = reader.take(length as u64).read_to_string(&mut form);
            answer(stream, "200 OK", format!("<title>{form}</title>").as_bytes());
        }
        "/heard" => {
            tell.send(()).unwrap();
            answer(stream, "200 OK", b"");
        }
        "/half" => {
            let half = count(&mut reader, length / 2, 0);
            let text = if wait() { "heard" } else { "silent" };
            let all = half + count(&mut reader, length - half, half);
            answer(stream, "200 OK", format!("{text} {all}").as_bytes());
        }
        // The browser sends everything again to the next address.
        "/moved" => {
            count(&mut reader, length, 0);
            answer(stream, "307 Moved\r\nLocation: /whole", b"");
        }
        "/whole" => {
            let all = count(&mut reader, length, 0);
            answer(stream, "200 OK", all.to_string().as_bytes());
        }
        // Says no before the body is here.
        "/early" => {
            answer(stream, "413 Too large", b"");
            count(&mut reader, length, 0);
        }
        "/large" => answer(stream, "200 OK", &vec![1; LARGE]),
        "/parts" => {
            let mut stream = stream;
            let _ = stream.set_nodelay(true);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\na");
            thread::sleep(Duration::from_millis(10));
            let _ = stream.write_all(b"b");
            let _ = stream.write_all(if wait() { b"c" } else { b"?" });
        }
        _ => answer(stream, "404 Not found", b""),
    }
}

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tell, heard) = sync_channel(9);
    let heard = Arc::new(Mutex::new(heard));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, tell, heard) = (stream.unwrap(), tell.clone(), heard.clone());
            thread::spawn(move || serve(&stream, &tell, &heard));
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
        let url = Url::parse(&format!("http://127.0.0.1:{port}/{path}")).unwrap();
        let page = engine.open(url, &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    // Waits until the script of the page has given it this title.
    let wait_for = |page: &Page, title: &str| {
        let end = Instant::now() + 2 * TIME_LIMIT;
        while page.title().as_deref() != Some(title) {
            assert!(Instant::now() < end, "expected {title:?} and not {:?}", page.title());
            engine.work();
            page.take_events();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };

    let all = LARGE;
    wait_for(&open("upload"), &format!("heard {all},true,true,{all},{all},true,true,{all},413,0"));
    println!("test a_page_hears_how_much_it_has_sent ... ok");

    wait_for(&open("form"), "owl=barn");
    println!("test a_form_is_sent_on_with_its_words ... ok");

    wait_for(&open("download"), "true,true,abc");
    println!("test a_page_hears_of_a_file_now_and_then ... ok");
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
