//! What a website can't pass off as something else: a question of a part of the page as one of the
//! page, and a page without an address as a page of the browser.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Control, Engine, EventLoopWaker, PageEvent, SimpleDialog, Surface};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 300);

/// Asks something once its frame is done, and then tries to become a page without an address.
const PAGE: &str = "<!DOCTYPE html><title>shop</title><iframe src='http://127.0.0.2:PORT/frame'>
    </iframe><script>
        onmessage = event => {
            if (event.data !== 'moved') {
                document.title = `${event.data} ${confirm('from the shop')}`;
                setTimeout(() => event.source.postMessage('move', '*'), 500);
                return;
            }
            location = 'data:text/html,<title>false</title>Please sign in';
            setTimeout(() => { document.title = 'still the shop'; }, 1000);
        };
    </script>";

/// Something in the page from another website, which asks in the name of the page.
const FRAME: &str = "<!DOCTYPE html><script>
        const answers = [alert('from the frame'), confirm('from the frame'), prompt('frame', 'x')];
        parent.postMessage(JSON.stringify(answers), '*');
        // A frame may still turn into something without an address.
        const next = '<script>parent.postMessage(`moved`, `*`)</' + 'script>';
        onmessage = () => { location = 'data:text/html,' + next; };
    </script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let other = TcpListener::bind(("127.0.0.2", port)).unwrap();
    for (listener, body) in [(listener, PAGE), (other, FRAME)] {
        let body = body.replace("PORT", &port.to_string());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                lines.take_while(|line| !line.is_empty()).for_each(drop);
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                     Connection: close\r\n\r\n{body}"
                );
            }
        });
    }

    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let address = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let page = engine.open(address.clone(), &surface, 1.0);
    page.resize(SIZE);
    page.show();

    let questions = RefCell::new(Vec::new());
    let expect = |title: &str| {
        let end = Instant::now() + TIME_LIMIT;
        while page.title().as_deref() != Some(title) {
            assert!(Instant::now() < end, "{title}: {:?}, {questions:?}", page.title());
            engine.work();
            for event in page.take_events() {
                match event {
                    PageEvent::NewFrame => _ = page.paint(),
                    PageEvent::Control(Control::SimpleDialog(question)) => {
                        questions.borrow_mut().push(question.message().to_owned());
                        if let SimpleDialog::Confirm(question) = question {
                            question.confirm();
                        }
                    }
                    _ => {}
                }
            }
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };

    // The frame gets the answer of someone who closed all its questions.
    expect("[null,false,null] true");
    assert_eq!(questions.take(), ["from the shop"]);
    println!("test only_the_page_in_the_tab_asks_the_person ... ok");
    // The frame has become something without an address by now, which harms nobody.
    expect("still the shop");
    assert_eq!(page.address(), Some(address));
    println!("test a_page_cannot_replace_itself_with_one_without_an_address ... ok");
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
