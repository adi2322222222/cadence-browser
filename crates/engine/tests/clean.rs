//! Opens a website in the person's own tabs and in clean pages at the same time, and looks at what
//! each of them finds, hears and loads. Nothing may get from one side to the other.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{
    Engine, EventLoopWaker, Page, PageEvent, Purpose, SiteStore, Surface, gather,
};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
/// How long the slow answer takes.
const SLOW: Duration = Duration::from_millis(600);

/// Says in the title what the page found, what it heard from other pages and which number the file
/// has. Then it stores something of each kind in its own name.
const SCRIPT: &str = "
    const names = text => text.split('; ').map(one => one.split('=')[0]).filter(name => name);
    const found = new Set([...names(SENT), ...names(document.cookie), ...Object.keys(localStorage)]);
    const heard = new Set();
    const channel = new BroadcastChannel('all');
    channel.onmessage = event => heard.add(event.data);
    window.onstorage = event => heard.add(event.key);
    document.cookie = `${WHO}-cookie=1; max-age=1000`;
    localStorage[`${WHO}-stored`] = 0;
    sessionStorage[`${WHO}-session`] = 1;
    let file = '';
    fetch('/file').then(answer => answer.text()).then(text => file = text);
    let rounds = 0;
    const list = names => [...names].sort().join('+') || 'nothing';
    setInterval(() => {
        rounds += 1;
        channel.postMessage(`${WHO}-said`);
        localStorage[`${WHO}-stored`] = rounds;
        if (file) document.title = `${list(found)}, ${list(heard)}, ${file}, ${rounds}`;
    }, 50);
    onclick = () => window.open('/?popup');";

struct Test {
    engine: Engine,
    wakeups: Receiver<()>,
    surface: Surface,
    address: Url,
    /// The pages that are open, so that all of them go on.
    pages: RefCell<Vec<Page>>,
}

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let store = Arc::new(Store::default());
    engine.keep_sites(Some(store.clone()));
    let surface = Surface::offscreen(SIZE).unwrap();
    let address = serve([127, 0, 0, 1]);
    let mut test = Test { engine, wakeups, surface, address, pages: RefCell::default() };

    // Who opens the website, and what is there already.
    test.opens("person1", false, "nothing", 1);
    test.opens("clean1", true, "nothing", 2);
    test.opens("clean2", true, "clean1-cookie+clean1-sent+clean1-stored", 2);
    test.opens("person2", false, "person1-cookie+person1-sent+person1-stored", 1);
    println!("test both_sides_find_only_their_own ... ok");

    // By now, everyone had many times to hear everyone else.
    test.hear(&["person2", "clean2", "clean1", "person1"]);
    println!("test both_sides_hear_only_their_own ... ok");

    assert_eq!(*store.changed.lock().unwrap(), BTreeSet::from(["127.0.0.1".to_owned()]));
    let kept = String::from_utf8(gather("127.0.0.1").unwrap()).unwrap();
    assert!(kept.contains("person1-stored") && kept.contains("person2-cookie"), "{kept}");
    assert!(!kept.contains("clean"), "the browser would keep this: {kept}");
    // Of a website that only a clean page opened, the browser doesn't even hear the name.
    let address = std::mem::replace(&mut test.address, serve([127, 0, 0, 2]));
    test.opens("elsewhere", true, "nothing", 3);
    test.address = address;
    test.pages.borrow_mut().pop();
    assert!(!store.changed.lock().unwrap().contains("127.0.0.2"));
    println!("test nothing_from_a_clean_page_is_kept ... ok");

    let popup = test.click(1);
    assert!(popup.is_clean());
    test.pages.borrow_mut().push(popup);
    let title = test.wait(4);
    assert!(title.starts_with("clean1-cookie") && !title.contains("person"), "{title}");
    println!("test what_a_clean_page_opens_is_clean ... ok");

    // Closes all clean pages, one of them while the website still thinks about an answer.
    test.pages.borrow_mut().retain(|page| !page.is_clean());
    test.opens("slow", true, "nothing", 4);
    test.pages.borrow_mut().pop();
    test.opens("clean3", true, "nothing", 5);
    let end = Instant::now() + SLOW * 2;
    while Instant::now() < end {
        test.turn();
    }
    test.opens("clean4", true, "clean3-cookie+clean3-sent+clean3-stored", 5);
    println!("test the_clean_side_goes_with_its_last_page ... ok");

    test.pages.borrow_mut().clear();
    test.opens(
        "person3",
        false,
        "person1-cookie+person1-sent+person1-stored+person2-cookie+\
         person2-sent+person2-stored",
        1,
    );
    println!("test the_side_of_the_person_stays ... ok");
}

impl Test {
    /// Opens the website, and looks at what it finds and at the number of the file.
    fn opens(&self, who: &str, clean: bool, finds: &str, file: u32) {
        let address = self.address.join(&format!("?{who}")).unwrap();
        let surface = self.surface.another().unwrap();
        let page = if clean {
            self.engine.open_clean(address, &surface, 1.0, true, Purpose::Use)
        } else {
            self.engine.open(address, &surface, 1.0)
        };
        assert_eq!(page.is_clean(), clean);
        page.show();
        let index = self.pages.borrow().len();
        self.pages.borrow_mut().push(page);
        let title = self.wait(index);
        let parts: Vec<_> = title.split(", ").collect();
        assert_eq!((parts[0], parts[2]), (finds, &*file.to_string()), "{who}");
    }

    /// Waits until a page says something and returns it.
    fn wait(&self, index: usize) -> String {
        let end = Instant::now() + TIME_LIMIT;
        loop {
            self.turn();
            let title = self.pages.borrow()[index].title().unwrap_or_default();
            if title.contains(", ") {
                return title;
            }
            assert!(Instant::now() < end, "page {index} says only {title:?}");
        }
    }

    /// Checks that each page hears the page with the name at its place, and nobody else.
    fn hear(&self, names: &[&str]) {
        let end = Instant::now() + TIME_LIMIT;
        let rounds = |title: &str| title.rsplit(", ").next().unwrap().parse::<u32>().unwrap();
        let first: Vec<_> = self.pages.borrow().iter().map(|page| page.title().unwrap()).collect();
        loop {
            self.turn();
            assert!(Instant::now() < end, "the pages are too slow");
            let titles: Vec<_> =
                self.pages.borrow().iter().map(|page| page.title().unwrap()).collect();
            if first.iter().zip(&titles).any(|(old, new)| rounds(new) < rounds(old) + 20) {
                continue;
            }
            for (title, name) in titles.iter().zip(names) {
                let heard = title.split(", ").nth(1).unwrap();
                assert_eq!(heard, format!("{name}-said+{name}-stored"), "{titles:?}");
            }
            return;
        }
    }

    /// Clicks into a page and returns the one that it opens.
    fn click(&self, index: usize) -> Page {
        self.pages.borrow()[index].click((50.0, 50.0), 1);
        let end = Instant::now() + TIME_LIMIT;
        loop {
            if let Some(page) = self.turn() {
                return page;
            }
            assert!(Instant::now() < end, "no page opened");
        }
    }

    fn turn(&self) -> Option<Page> {
        let _ = self.wakeups.recv_timeout(Duration::from_millis(5));
        self.engine.work();
        let mut opened = None;
        for page in &*self.pages.borrow() {
            for event in page.take_events() {
                match event {
                    PageEvent::NewFrame => drop(page.paint()),
                    PageEvent::Opened(page) => {
                        page.show();
                        opened = Some(page);
                    }
                    _ => {}
                }
            }
        }
        opened
    }
}

#[derive(Default)]
struct Store {
    changed: Mutex<BTreeSet<String>>,
}

impl SiteStore for Store {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn changed(&self, site: &str) {
        self.changed.lock().unwrap().insert(site.to_owned());
    }
}

/// Starts a website at one of the many addresses that lead to this computer, and returns it.
fn serve(host: [u8; 4]) -> Url {
    let listener = TcpListener::bind((Ipv4Addr::from(host), 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            thread::spawn(|| answer(stream.unwrap()));
        }
    });
    Url::parse(&address).unwrap()
}

fn answer(mut stream: TcpStream) {
    static FILES: AtomicU32 = AtomicU32::new(0);

    let lines = BufReader::new(&stream).lines().map_while(Result::ok);
    let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
    let Some(path) = request.first().and_then(|line| line.split(' ').nth(1)) else { return };
    let mut headers = request.iter().filter_map(|line| line.split_once(": "));
    let sent = headers.find(|(name, _)| name.eq_ignore_ascii_case("cookie"));
    let sent = sent.map_or("", |(_, cookies)| cookies);
    let who = path.trim_start_matches("/?");
    let (kind, extra, body) = match path {
        "/file" => {
            let number = FILES.fetch_add(1, Ordering::Relaxed) + 1;
            ("text/plain", "Cache-Control: max-age=1000".to_owned(), number.to_string())
        }
        "/late" => {
            thread::sleep(SLOW);
            ("text/plain", "Set-Cookie: late=1; Max-Age=1000".to_owned(), String::new())
        }
        _ => {
            let late = if who == "slow" { "fetch('/late');" } else { "" };
            let page = format!(
                "<link rel=icon href='data:,'><body style='height: 300px'><script>
                 const SENT = '{sent}', WHO = '{who}'; {late} {SCRIPT}</script>"
            );
            ("text/html", format!("Set-Cookie: {who}-sent=1; Max-Age=1000; HttpOnly"), page)
        }
    };
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n{extra}\r\n\
         Connection: close\r\n\r\n{body}"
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
