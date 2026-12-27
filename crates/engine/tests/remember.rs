//! Starts the browser again and looks at what a website still finds there.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Page, SiteStore, Surface, forget_site, gather};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);
/// What a new browser gets as its first argument.
const AGAIN: &str = "--again";

/// The title is what the page found: in the request, in its cookies and in its storage. Then it
/// stores something of each kind.
const SCRIPT: &str = "
    const names = text => text.split('; ').map(one => one.split('=')[0]).sort().join('+');
    const found = [names(SENT), names(document.cookie), Object.keys(localStorage).sort().join('+')];
    document.cookie = 'lasting=1; max-age=1000';
    document.cookie = 'short=1';
    localStorage.stored = 'much '.repeat(1000);
    sessionStorage.gone = 1;
    if (location.search === '?delete') {
        document.cookie = 'lasting=; max-age=0';
        localStorage.clear();
    }
    document.title = found.map(names => names || 'nothing').join(', ');";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let arguments: Vec<_> = env::args().skip(1).collect();
    if let [again, folder, address, titles @ ..] = &*arguments
        && again == AGAIN
    {
        return browse(Path::new(folder), address, titles);
    }

    let [main, other] = [serve([127, 0, 0, 1], None), serve([127, 0, 0, 2], None)];
    let around = serve([127, 0, 0, 3], Some(main.clone()));
    let folder = tempfile::tempdir().unwrap();
    let browse = |address: &str, titles: &[&str]| {
        let mut browser = Command::new(env::current_exe().unwrap());
        browser.arg(AGAIN).arg(folder.path()).arg(address).args(titles);
        assert!(browser.status().unwrap().success(), "{address} should find {titles:?}");
    };
    let (nothing, everything) = ("nothing, nothing, nothing", "hidden+lasting, lasting, stored");
    let now = "hidden+lasting+short, lasting+short, stored";
    browse(&main, &[nothing, now]);
    // A cookie without an end is only for as long as the browser is open.
    browse(&main, &[everything, now]);
    // Other websites don't find it, and neither does this one inside another one.
    browse(&other, &[nothing]);
    browse(&around, &[nothing]);
    // A site can delete its things.
    browse(&format!("{main}?delete"), &[everything]);
    browse(&main, &["hidden, nothing, nothing"]);
    // So can the person.
    browse(&main, &[everything, "forget", nothing]);
    browse(&main, &[everything, "forget 127.0.0.2", now]);
    browse(&main, &[everything, "forget 127.0.0.1", nothing]);
    println!("test a_website_finds_what_it_stored ... ok");
}

/// Opens `address` in a browser that has `folder`, and loads it once more for each title.
fn browse(folder: &Path, address: &str, titles: &[String]) {
    let temporary = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        temporary.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let store = Arc::new(Store { folder: folder.to_owned(), changes: Mutex::default() });
    engine.keep_sites(Some(store.clone()));
    let surface = Surface::offscreen(SIZE).unwrap();
    let mut page: Option<Page> = None;
    for title in titles {
        if title == "forget" {
            engine.forget_sites();
            continue;
        }
        if let Some(site) = title.strip_prefix("forget ") {
            forget_site(site);
            continue;
        }
        // A new tab every time, so that nothing is left of the page before.
        let page = page.insert(engine.open(Url::parse(address).unwrap(), &surface, 1.0));
        page.resize(SIZE);
        page.show();
        let end = Instant::now() + TIME_LIMIT;
        while page.title().as_deref() != Some(title) {
            assert!(Instant::now() < end, "expected {title:?} and not {:?}", page.title());
            engine.work();
            page.take_events();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    }
    // The page changes everything before it changes its title.
    // In the head of the loop, the list would stay locked until its end. But whoever changes a cookie
    // waits for the list, and `gather` waits for the cookies.
    let changes = std::mem::take(&mut *store.changes.lock().unwrap());
    for (site, times) in changes {
        println!("{site} changed something {times} times");
        fs::write(folder.join(&site), gather(&site).unwrap()).unwrap();
    }
    assert_eq!(gather("never.example").unwrap(), b"");
}

struct Store {
    folder: PathBuf,
    changes: Mutex<HashMap<String, usize>>,
}

impl SiteStore for Store {
    fn load(&self, site: &str) -> Option<Vec<u8>> {
        fs::read(self.folder.join(site)).ok()
    }

    fn changed(&self, site: &str) {
        *self.changes.lock().unwrap().entry(site.to_owned()).or_default() += 1;
    }
}

/// Starts a website and returns its address. If it is `around` another one, the title is what that
/// one finds.
fn serve(host: [u8; 4], around: Option<String>) -> String {
    let listener = TcpListener::bind((Ipv4Addr::from(host), 0)).unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let mut headers = request.iter().filter_map(|line| line.split_once(": "));
            let sent = headers.find(|(name, _)| name.eq_ignore_ascii_case("cookie"));
            let sent = sent.map_or("", |(_, cookies)| cookies);
            let body = match &around {
                // It names an icon, so that Servo doesn't ask for `/favicon.ico`. The answer to that
                // could bring a cookie right after the person deleted them all.
                None => format!(
                    "<link rel=icon href='data:,'><body><script>const SENT = '{sent}';{SCRIPT}
                         if (parent !== window) parent.postMessage(document.title, '*');</script>"
                ),
                Some(address) => format!(
                    "<body><script>onmessage = event => document.title = event.data;</script>
                     <iframe src='{address}'></iframe>"
                ),
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Set-Cookie: hidden=1; Max-Age=1000; HttpOnly\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    address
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
