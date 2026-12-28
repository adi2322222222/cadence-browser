//! What the websites of today expect from a browser: to notice what is on the screen, fonts with all
//! weights in one file, encryption of their own, parts that go by the size of the box around them, and to
//! know whether it is night.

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

/// Boxes whose size decides about what is in them, as on GitHub's front page. Chrome says the same.
const BOXES: &str = "<!DOCTYPE html><style>
        body { margin: 0; width: 400px }
        .room { container-type: inline-size }
        .hall { container-type: size }
        .words::after { content: 'small'; display: block; width: 10px }
        @container (min-width: 300px) { .words::after { width: 30px } }
        @container side (width < 150px) and (height > 50px) { .deep { height: 7px } }
        .twins { display: grid; grid-template-columns: 100px 300px }
        b, i { display: block; width: 50cqw }
        @container (min-width: 200px) { i { height: 9px } }
        .slow { width: 10px; transition: width 1000s }
        @container (min-width: 1px) { .slow { width: 50px } }
    </style>
    <div id=picture class=hall style='width: 160px; aspect-ratio: 16 / 10; padding: 5px'>
        <div id=half style='width: 50cqw; height: 50cqh'></div><div style='height: 900px'></div>
    </div>
    <div style='display: flex; height: 30px'><div id=shrinks class=room>many words</div></div>
    <div id=flat class=hall>words</div>
    <div class='room words' id=wide><div class=words id=inside></div></div>
    <div class=hall style='container-name: side; width: 25%; height: 60px'>
        <div class=room id=second style='width: 50cqw'><div class=deep id=deep style='width: 50cqw'>
        </div></div></div>
    <div class=room><div class=slow id=slow></div></div>
    <div id=late style='width: 200px'><div id=follows style='width: 10cqw'></div></div>
    <div class=twins><div class=room><b><i id=left></i></b></div><div class=room><b><i id=right></i></b>
        </div></div>
    <div id=none style='width: 10cqw'></div>
    <script>
        const get = id => document.getElementById(id);
        const say = (...ids) => ids.map(id => get(id).offsetWidth + 'x' + get(id).offsetHeight);
        const after = id => getComputedStyle(get(id), '::after').width;
        const heard = [...say('picture', 'half', 'shrinks', 'flat'), after('inside'),
            ...say('second', 'deep', 'slow', 'follows', 'none',
            'left', 'right')];
        get('picture').style.width = '320px';
        get('wide').style.width = '299px';
        late.className = 'room';
        heard.push('then', ...say('half'), after('inside'), ...say('follows'));
        late.style.width = '100px';
        const child = follows.appendChild(document.createElement('p'));
        child.style.width = '20cqw';
        heard.push(child.offsetWidth, ...say('follows'));
        late.className = '';
        heard.push(...say('follows'));
        const rule = document.styleSheets[0].cssRules[5];
        heard.push(rule.constructor.name, rule.containerName, rule.containerQuery, rule.cssRules.length);
        document.title = heard.join(' ');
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
                "/boxes" => ("text/html", BOXES.as_bytes()),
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

    wait_for(
        &open("boxes"),
        "170x110 80x50 0x30 400x0 30px 50x7 25x7 50x0 40x0 40x0 50x0 150x9 \
         then 160x100 10px 20x0 20 10x0 40x0 \
         CSSContainerRule side (width < 150px) and (height > 50px) 1",
    );
    println!("test boxes_decide_about_what_is_in_them ... ok");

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
