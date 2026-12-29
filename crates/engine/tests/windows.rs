//! Which windows know each other. One that opens another one can talk to it, unless a website forbids
//! that for its pages.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, PageEvent, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// Opens a window at a click, and then says all the time what it can find out about it.
const OPENER: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,>
    <body style='height: 90vh'><script>
        const [how, address] = decodeURIComponent(location.hash.slice(1)).split(' ');
        const heard = new Set();
        onmessage = event => heard.add(event.data);
        const open = {
            normal: () => window.open(address, 'other'),
            alone: () => window.open(address, 'other', 'noopener'),
            form: () => {
                const opened = window.open('', 'other');
                const form = document.createElement('form');
                Object.assign(form, { method: 'post', action: address, target: 'other' });
                form.innerHTML = '<input name=order value=ticket>';
                document.body.append(form);
                form.submit();
                return opened;
            },
        };
        onclick = () => {
            const other = open[how]();
            if (!other) document.title = 'knows nobody';
            else setInterval(() => {
                other.postMessage('the opener', '*');
                const state = other.closed ? 'closed' : 'open';
                document.title = `${state}, ${other.length} frames, heard ${[...heard].join() || 'nobody'}`;
            }, 30);
        };
        // A click counts only on something that is there to see.
        const ready = () => { document.title = 'ready'; };
        requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(ready, 50)));
    </script>";

/// What the window shows. The second half of it comes a moment later.
const OPENED: &str = "<!DOCTYPE html><title>none</title><link rel=icon href=data:,>
    <iframe srcdoc=one></iframe>HALF<iframe srcdoc=two></iframe><script>
        const heard = new Set();
        onmessage = event => heard.add(event.data);
        let rounds = 0;
        setInterval(() => {
            opener?.postMessage('the window', '*');
            rounds += 1;
            const state = opener ? `opened as ${name}` : 'alone';
            if (rounds > 20) {
                document.title = `METHOD, ${state}, ${frames.length} frames, heard ${[...heard].join() || 'nobody'}`;
            }
        }, 30);
    </script>";

/// Everything that a website was asked for.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Test {
    engine: Engine,
    wakeups: Receiver<()>,
    surface: Surface,
    shop: Url,
}

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let rules = Arc::new(|_: &Request| Verdict::Allow);
    let engine = Engine::start(Box::new(Waker(sender)), folder.path(), rules);
    let surface = Surface::offscreen(SIZE).unwrap();
    let test = Test { engine, wakeups, surface, shop: serve([127, 0, 0, 1]) };
    let shop = test.shop.as_str();
    let bank = serve([127, 0, 0, 2]);

    const BOTH: [&str; 2] =
        ["open, 2 frames, heard the window", "GET, opened as other, 2 frames, heard the opener"];
    const NOBODY: [&str; 2] =
        ["closed, 0 frames, heard nobody", "GET, alone, 2 frames, heard nobody"];

    let (opener, opened) = test.open("", "normal", &format!("{bank}page"), BOTH);
    drop(opened);
    test.wait(&opener, "closed, 0 frames, heard the window");
    drop(opener);
    println!("test a_window_and_who_opened_it_know_each_other ... ok");

    for wish in ["same-origin", "same-origin-allow-popups", "noopener-allow-popups"] {
        for website in [bank.as_str(), shop] {
            test.open("", "normal", &format!("{website}page?{wish}"), NOBODY);
        }
    }
    println!("test a_website_can_forbid_that ... ok");

    test.open("?same-origin", "normal", &format!("{shop}page?same-origin"), BOTH);
    test.open("?same-origin", "normal", &format!("{bank}page"), NOBODY);
    test.open("?same-origin-allow-popups", "normal", &format!("{bank}page"), BOTH);
    println!("test a_website_can_forbid_that_for_what_it_opens ... ok");

    // Another address leads there, and that one forbids it.
    test.open("", "normal", &format!("{shop}lead?same-origin&{bank}page"), NOBODY);
    test.open("", "normal", &format!("{shop}lead?same-origin&{shop}page"), NOBODY);
    println!("test an_address_on_the_way_can_forbid_that ... ok");

    ASKED.lock().unwrap().clear();
    let after_form = [NOBODY[0], "POST, alone, 2 frames, heard nobody"];
    for website in [bank.as_str(), shop] {
        test.open("", "form", &format!("{website}buy?same-origin"), after_form);
    }
    let asked = ASKED.lock().unwrap().iter().filter(|line| line.contains("buy")).count();
    assert_eq!(asked, 2, "nobody wants to buy the same ticket twice");
    println!("test a_website_gets_a_form_only_once ... ok");

    for website in [bank.as_str(), shop] {
        test.open("", "alone", &format!("{website}page"), ["knows nobody", NOBODY[1]]);
    }
    println!("test who_opens_a_window_can_do_without_it ... ok");
}

impl Test {
    /// Opens the shop, lets it open another window with this address, and looks at what both of them
    /// say in the end.
    fn open(&self, wish: &str, how: &str, address: &str, titles: [&str; 2]) -> (Page, Page) {
        let mut place = self.shop.join(&format!("opener{wish}")).unwrap();
        place.set_fragment(Some(&format!("{how}%20{address}")));
        let opener = self.engine.open(place, &self.surface, 1.0);
        opener.resize(SIZE);
        opener.show();
        self.wait(&opener, "ready");
        opener.click((200.0, 150.0), 1);
        let opened = RefCell::new(None);
        self.wait_until(&opener, &opened, || opened.borrow().is_some(), "no window");
        let opened = opened.into_inner().unwrap();
        opened.resize(SIZE);
        opened.show();
        self.wait(&opened, titles[1]);
        // By now, everyone had many times to hear the other one.
        self.wait(&opener, titles[0]);
        assert_eq!(opened.title().as_deref(), Some(titles[1]));
        (opener, opened)
    }

    fn wait(&self, page: &Page, title: &str) {
        let is_there = || page.title().as_deref() == Some(title);
        self.wait_until(page, &RefCell::default(), is_there, title);
    }

    fn wait_until(
        &self,
        page: &Page,
        opened: &RefCell<Option<Page>>,
        is_done: impl Fn() -> bool,
        what: &str,
    ) {
        let end = Instant::now() + TIME_LIMIT;
        while !is_done() {
            assert!(Instant::now() < end, "{what}: {:?}, {:?}", page.address(), page.title());
            self.engine.work();
            for event in page.take_events() {
                match event {
                    PageEvent::NewFrame => drop(page.paint()),
                    PageEvent::Opened(page) => *opened.borrow_mut() = Some(page),
                    _ => {}
                }
            }
            let _ = self.wakeups.recv_timeout(Duration::from_millis(16));
        }
    }
}

/// Starts a website and returns its address.
fn serve(address: [u8; 4]) -> Url {
    let listener = TcpListener::bind((Ipv4Addr::from(address), 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            thread::spawn(|| answer(stream.unwrap()));
        }
    });
    Url::parse(&address).unwrap()
}

fn answer(mut stream: TcpStream) {
    let lines = BufReader::new(&stream).lines().map_while(Result::ok);
    let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
    let Some((method, path)) = request.first().and_then(|line| line.split_once(' ')) else {
        return;
    };
    let path = path.split(' ').next().unwrap_or_default();
    ASKED.lock().unwrap().push(format!("{method} {path}"));
    let (path, rest) = path.split_once('?').unwrap_or((path, ""));
    let (wish, to) = rest.split_once('&').unwrap_or((rest, ""));
    let body = if path == "/opener" { OPENER } else { OPENED }.replace("METHOD", method);
    let status =
        if to.is_empty() { "200 OK".to_owned() } else { format!("302 On\r\nLocation: {to}") };
    let (one, two) = body.split_once("HALF").unwrap_or((&body, ""));
    let length = one.len() + two.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
         Cross-Origin-Opener-Policy: {wish}\r\nConnection: close\r\n\r\n{one}"
    );
    let _ = stream.flush();
    if !two.is_empty() {
        thread::sleep(Duration::from_millis(200));
        let _ = stream.write_all(two.as_bytes());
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
