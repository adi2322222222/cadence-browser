//! Reads files on the clean side without a page, and opens a page there that is only for reading.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Unwanted, Url, Verdict};
use hedgewren_engine::{
    Contents, Engine, EventLoopWaker, Failure, Later, Page, PageEvent, Purpose, Stay, Surface,
    read_file,
};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const MEGABYTE: usize = 1024 * 1024;

const PAGE: &str = "
    <title>Owls &amp; more</title><style>
        @font-face { font-family: a; src: url(/font); }
        body { font-family: a; background: url(/background); }
        .away { display: none; } .faint { opacity: 0.01; } em { display: block; }
    </style>
    <p class=away>gone</p><p class=faint>faint</p><p style='visibility: hidden'>hidden</p>
    <img src=/picture alt='An \"owl\"'><video src=/film></video>
    <h1 id=top>Owls</h1><em>34 cm</em><details><summary>More</summary><b>folded</b></details>
    <div id=root></div><div id=host></div><textarea>typed</textarea>
    <a href='#' onclick='this.textContent = 5'>More</a><button disabled>Off</button>
    <form method=post action=/order><button>Order</button><input type=button value=Look
        onclick='this.value = 7'></form>
    <script>
        document.getElementById('host').attachShadow({ mode: 'open' }).innerHTML = '<p>inside';
        fetch('/list').then(answer => answer.text()).then(text => {
            document.getElementById('root').innerHTML = `<a href=/barn>${text}</a>`;
            document.title += '!';
        });
    </script>";

/// How often the website was asked for each address.
static ASKED: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Mutex::default);

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let rules = |request: &Request| match request.url.path() {
        "/ad" => Verdict::Block(Unwanted::Ad, None),
        "/trap" => Verdict::Block(Unwanted::Harmful, None),
        _ => match request.url.query() {
            Some("from=letter") => {
                let mut address = request.url.clone();
                address.set_query(None);
                Verdict::OpenInstead(address)
            }
            _ => Verdict::Allow,
        },
    };
    let engine = Engine::start(Box::new(Waker(sender)), folder.path(), Arc::new(rules));
    let address = serve();
    let read = |side: &Stay, path: &str| read(side, &address.join(path).unwrap(), true);

    // There is no page yet, so the engine has no other reason to know how to do this.
    let side = Stay::new();
    let file = read(&side, "/cookies");
    assert_eq!((file.status, &*file.bytes), (200, &b"none"[..]));
    assert_eq!(file.kind.as_deref(), Some("text/html"));
    assert_eq!(file.charset.as_deref(), Some("windows-1252"));
    assert_eq!(read(&side, "/cookies").bytes, b"seen=1");
    println!("test files_come_without_a_page ... ok");

    let file = read(&side, "/moved?from=letter");
    assert_eq!(file.address, Some(address.join("/cookies").unwrap()));
    assert_eq!((file.status, &*file.bytes), (200, &b"seen=1"[..]));
    assert_eq!(asked("/moved"), 1, "the address still has its tracking code");
    let file = read(&side, "/nothing");
    assert_eq!((file.status, file.failure), (404, None));
    assert_eq!((file.retry_after.as_deref(), &*file.bytes), (Some("7"), &b"Nothing here"[..]));
    let file = read(&side, "/endless");
    assert_eq!((file.bytes.len(), file.failure), (4 * MEGABYTE, None));
    println!("test the_answer_says_what_it_is ... ok");

    assert_eq!(read(&side, "/ad").failure, Some(Failure::Blocked));
    assert_eq!(read(&side, "/trap").failure, Some(Failure::Harmful));
    assert_eq!(read(&side, "/around").failure, Some(Failure::Harmful));
    assert_eq!(self::read(&side, &address, false).failure, Some(Failure::Blocked));
    let nobody = Url::parse("http://127.0.0.1:1/").unwrap();
    assert_eq!(self::read(&side, &nobody, true).failure, Some(Failure::NoAnswer));
    assert_eq!([asked("/ad"), asked("/trap"), asked("/")], [0; 3]);
    println!("test the_rules_count_here_too ... ok");

    let surface = Surface::offscreen(PhysicalSize::new(400, 300)).unwrap();
    let test = Test { engine, wakeups };
    let person = test.engine.open(address.join("/person").unwrap(), &surface, 1.0);
    person.show();
    test.wait_for(&person, "none");
    person.reload();
    test.wait_for(&person, "person=1");
    assert_eq!(read(&side, "/cookies").bytes, b"seen=1");
    drop(side);
    let side = Stay::new();
    assert_eq!(read(&side, "/cookies").bytes, b"none", "something is left of the side before");
    println!("test nobody_is_signed_in_there ... ok");

    let page = address.join("/page").unwrap();
    let page = test.engine.open_clean(page, &surface.another().unwrap(), 1.0, true, Purpose::Read);
    page.show();
    drop(side);
    let end = Instant::now() + TIME_LIMIT;
    while page.title().as_deref() != Some("Owls & more!") {
        test.turn(&page);
        assert!(Instant::now() < end, "the scripts don't run");
    }
    let file = test.file(&page);
    for wanted in [
        "<title>Owls &#38; more!</title>",
        "<h1 id=\"top\">Owls</h1>",
        "alt=\"An &#34;owl&#34;\"",
        "<em style=\"display:block\">34 cm</em>",
        "<b>folded</b>",
        "<a href=\"/barn\">Barn owl</a>",
        "<p>inside</p>",
    ] {
        assert!(file.contains(wanted), "{wanted} is not in {file}");
    }
    // Whatever leads nowhere can be a button.
    assert_eq!(file.matches("data-button=").count(), 4, "{file}");
    let mut said = Vec::new();
    for name in ["More", "Off", "Order", "Look"] {
        let place =
            file.find(&format!("\"{name}\" data")).or_else(|| file.find(&format!(">{name}<")));
        let place = place.unwrap_or_else(|| panic!("no {name} in {file}"));
        let start = file[..place].rfind('<').unwrap();
        let (_, number) = file[start..].split_once("data-button=\"").unwrap();
        let number = number.split('"').next().unwrap().parse().unwrap();
        said.push(test.wait(&page, page.press_button(number)).what);
    }
    assert_eq!(said, ["ok", "disabled", "refused", "ok"]);
    assert_eq!(test.wait(&page, page.press_button(99)).what, "gone");
    let after = test.file(&page);
    assert!(after.contains(">5</a>") && after.contains("value=\"7\""), "{after}");
    assert_eq!(asked("/order"), 0);
    for hidden in ["gone", "faint</p>", ">hidden", "attachShadow", "@font-face"] {
        assert!(!file.contains(hidden), "{hidden} is in {file}");
    }
    assert_eq!([asked("/picture"), asked("/background"), asked("/font"), asked("/film")], [0; 4]);
    assert_eq!(asked("/list"), 1);
    println!("test a_page_for_reading_loads_no_pictures ... ok");
}

fn read(side: &Stay, address: &Url, may_go_home: bool) -> Contents {
    let file = read_file(side, address, may_go_home).unwrap();
    assert!(file.wait(TIME_LIMIT), "{address} doesn't arrive");
    file.take()
}

struct Test {
    engine: Engine,
    wakeups: Receiver<()>,
}

impl Test {
    fn turn(&self, page: &Page) {
        let _ = self.wakeups.recv_timeout(Duration::from_millis(5));
        self.engine.work();
        for event in page.take_events() {
            if let PageEvent::NewFrame = event {
                page.paint();
            }
        }
    }

    fn file(&self, page: &Page) -> String {
        self.wait(page, page.file())
    }

    fn wait<T: 'static>(&self, page: &Page, later: Later<T>) -> T {
        let end = Instant::now() + TIME_LIMIT;
        loop {
            self.turn(page);
            if let Some(answer) = later.take() {
                return answer.unwrap();
            }
            assert!(Instant::now() < end, "the page doesn't answer");
        }
    }

    fn wait_for(&self, page: &Page, text: &str) {
        let end = Instant::now() + TIME_LIMIT;
        while !page.title().is_some_and(|title| title.contains(text)) {
            self.turn(page);
            assert!(Instant::now() < end, "{:?} is not {text}", page.title());
        }
    }
}

fn asked(path: &str) -> usize {
    ASKED.lock().unwrap().get(path).copied().unwrap_or_default()
}

fn serve() -> Url {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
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
    let Some(path) = request.first().and_then(|line| line.split(' ').nth(1)) else { return };
    *ASKED.lock().unwrap().entry(path.to_owned()).or_default() += 1;
    let mut headers = request.iter().filter_map(|line| line.split_once(": "));
    let sent = headers.find(|(name, _)| name.eq_ignore_ascii_case("cookie"));
    let sent = sent.map_or("none", |(_, cookies)| cookies);
    let (status, extra, body) = match path {
        "/cookies" => (
            "200 OK",
            "Content-Type: text/html; charset=windows-1252\r\nSet-Cookie: seen=1; Max-Age=1000",
            sent.to_owned(),
        ),
        // The same in a page of the person, whose title says it.
        "/person" => (
            "200 OK",
            "Content-Type: text/html\r\nSet-Cookie: person=1; Max-Age=1000",
            format!("<title>{sent}</title>"),
        ),
        "/moved" => ("302 Found", "Location: /cookies", String::new()),
        "/around" => ("302 Found", "Location: /trap", String::new()),
        "/nothing" => ("404 Not Found", "Retry-After: 7", "Nothing here".to_owned()),
        "/endless" => ("200 OK", "Content-Type: text/plain", "x".repeat(6 * MEGABYTE)),
        "/page" => ("200 OK", "Content-Type: text/html", PAGE.to_owned()),
        "/list" => ("200 OK", "Content-Type: text/plain", "Barn owl".to_owned()),
        _ => ("200 OK", "Content-Type: text/html", String::new()),
    };
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\n{extra}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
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
