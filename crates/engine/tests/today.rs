//! What the websites of today expect from a browser: to notice what is on the screen, fonts with all
//! weights in one file, encryption of their own, and to know whether it is night.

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

/// Fills a picture only once it is on the screen, as many websites do with everything.
const SCREEN: &str = "<!DOCTYPE html><div id=near>near</div><div style='height: 2000px'></div>
    <div id=far>far</div><script>
        const seen = [];
        const watcher = new IntersectionObserver(changes => {
            for (const { isIntersecting, target } of changes) {
                if (!isIntersecting) continue;
                watcher.unobserve(target);
                seen.push(target.id);
                document.title = seen;
                far.scrollIntoView();
            }
        });
        for (const part of [near, far]) watcher.observe(part);
    </script>";

/// The only letter in `weights.ttf` is as wide as its weight, in thousandths of its size.
const WEIGHTS: &str = "<!DOCTYPE html><style>
        @font-face { font-family: weights; src: url(/weights.ttf); font-weight: 100 900 }
        span { font: 100px weights }
    </style>
    <span style='font-weight: 100'>A</span> <span style='font-weight: 400'>A</span>
    <span style='font-weight: 900'>A</span>
    <span style='font-variation-settings: \"wght\" 600'>A</span><script>
        document.fonts.ready.then(() => {
            const widths = [...document.querySelectorAll('span')].map(span => span.offsetWidth);
            document.title = widths;
        });
    </script>";

/// The first three answers are the ones in the standards: FIPS 180-2 for `abc`, test case 2 of the
/// GCM specification, and RFC 7914 for `passwd` and `salt`.
const SECRETS: &str = "<!DOCTYPE html><script>
        const { subtle } = crypto;
        const text = word => new TextEncoder().encode(word);
        const show = data => new Uint8Array(data).toHex?.() ??
            [...new Uint8Array(data)].map(byte => byte.toString(16).padStart(2, '0')).join('');
        const sum = async () => show(await subtle.digest('SHA-256', text('abc'))).slice(0, 8);
        const lock = async () => {
            const key = await subtle.importKey('raw', new Uint8Array(16), 'AES-GCM', false,
                ['encrypt']);
            const way = { name: 'AES-GCM', iv: new Uint8Array(12) };
            return show(await subtle.encrypt(way, key, new Uint8Array(16))).slice(0, 8);
        };
        const stretch = async () => {
            const key = await subtle.importKey('raw', text('passwd'), 'PBKDF2', false,
                ['deriveBits']);
            const way = { name: 'PBKDF2', hash: 'SHA-256', salt: text('salt'), iterations: 1 };
            return show(await subtle.deriveBits(way, key, 512)).slice(0, 8);
        };
        const sign = async () => {
            const pair = await subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, false,
                ['sign', 'verify']);
            const way = { name: 'ECDSA', hash: 'SHA-256' };
            const signature = await subtle.sign(way, pair.privateKey, text('mine'));
            const check = word => subtle.verify(way, pair.publicKey, signature, text(word));
            return [await check('mine'), await check('yours')];
        };
        // Keys that shouldn't leave the page don't.
        const keep = async () => {
            const key = await subtle.generateKey({ name: 'AES-GCM', length: 256 }, false,
                ['encrypt']);
            return subtle.exportKey('raw', key).catch(error => error.name);
        };
        Promise.all([sum(), lock(), stretch(), sign(), keep()])
            .then(answers => { document.title = answers; }, error => { document.title = error; });
    </script>";

/// Says what a page in it from another website hears, too.
const NIGHT: &str = "<!DOCTYPE html><style>
        :root { width: 100px }
        @media (prefers-color-scheme: dark) { :root { width: 200px } }
    </style><p id=clock></p><script>
        // Most pages change something all the time, and Servo then looks only at that part.
        setInterval(() => { clock.textContent = Date.now(); }, 5);
        // And they leave so much behind that Servo throws away what nobody needs.
        for (let i = 0; i < 300; i++) new Uint8Array(1e6).fill(i);
        const night = matchMedia('(prefers-color-scheme: dark)');
        const say = () => (night.matches ? 'night' : 'day') + document.documentElement.offsetWidth;
        const heard = [say()];
        let inside = '';
        const tell = () => {
            if (parent !== window) parent.postMessage(heard.join(), '*');
            else document.title = `${heard} around ${inside}`;
        };
        night.onchange = () => { heard.push(say()); tell(); };
        onmessage = event => { inside = event.data; tell(); };
        if (parent !== window) tell();
    </script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let around = format!("{NIGHT}<iframe src='http://localhost:{port}/night'></iframe>");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let path = request.first().and_then(|line| line.split(' ').nth(1)).unwrap_or("/");
            let (kind, body) = match path {
                "/screen" => ("text/html", SCREEN.as_bytes()),
                "/weights" => ("text/html", WEIGHTS.as_bytes()),
                "/weights.ttf" => ("font/ttf", &include_bytes!("weights.ttf")[..]),
                "/secrets" => ("text/html", SECRETS.as_bytes()),
                "/night" => ("text/html", NIGHT.as_bytes()),
                "/around" | "/around?again" => ("text/html", around.as_bytes()),
                _ => ("text/plain", &b"nothing"[..]),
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
    let address = |path: &str| Url::parse(&format!("http://127.0.0.1:{port}/{path}")).unwrap();
    let open = |path: &str| {
        let page = engine.open(address(path), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page
    };
    // Waits until the script of the page has given it this title.
    let wait_for = |page: &Page, title: &str| {
        let end = Instant::now() + TIME_LIMIT;
        while page.title().as_deref() != Some(title) {
            assert!(Instant::now() < end, "expected {title:?} and not {:?}", page.title());
            engine.work();
            page.take_events();
            page.paint();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };

    wait_for(&open("screen"), "near,far");
    println!("test websites_notice_what_is_on_the_screen ... ok");

    wait_for(&open("weights"), "10,40,90,60");
    println!("test one_font_has_every_weight ... ok");

    wait_for(&open("secrets"), "ba7816bf,0388dace,55ac046e,true,false,InvalidAccessError");
    println!("test websites_can_encrypt ... ok");

    let page = open("around");
    wait_for(&page, "day100 around day100");
    page.set_night(true);
    wait_for(&page, "day100,night200 around day100,night200");
    // The next page hears it from its first script on, and so does one in a new tab.
    page.load(address("around?again"));
    wait_for(&page, "night200 around night200");
    page.set_night(false);
    wait_for(&page, "night200,day100 around night200,day100");
    let page = engine.open(address("around"), &surface, 1.0);
    page.set_night(true);
    page.resize(SIZE);
    page.show();
    wait_for(&page, "night200 around night200");
    println!("test websites_know_when_it_is_night ... ok");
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
