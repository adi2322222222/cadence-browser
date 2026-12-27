//! Clicks through what `helper.js` adds to a page, and what a page may only do after a click: save
//! files, copy, open links behind the page, take files, and fill the screen.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{
    Control, Engine, Errand, EventLoopWaker, PageEvent, Progress, RgbColor, Surface,
};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 600);
/// How far one row of the page is from the next one.
const ROW: f32 = 40.0;

/// Every row has one thing to click. The title says what the page noticed of it.
const PAGE: &str = "<!DOCTYPE html><title>start</title><style>
        body { margin: 0 } body > * { position: absolute; left: 0; width: 300px; height: 30px }

    </style>
    <a style='top: 0' href='/plain' download='mine.txt'>save</a>
    <a style='top: 40px' href='/plain' download onclick='say(`stopped`); return false'>no</a>
    <button style='top: 80px' onclick='made()'>made here</button>
    <a style='top: 120px' href='/other'>behind</a>
    <button style='top: 160px' onclick='copy()'>copy</button>
    <button style='top: 200px' onclick='copyField()'>copy the old way</button>
    <input style='top: 240px' id=field value='old way'>
    <input style='top: 280px' id=target>
    <input style='top: 320px' id=files type=file multiple>
    <input style='top: 360px' id=color type=color value='#336699'>
    <button style='top: 400px' onclick='document.documentElement.requestFullscreen()'>full</button>
    <button style='top: 440px' onclick='read()'>read</button>
    <a style='top: 480px' href='/plain' download='kept.txt'
        onclick='event.stopPropagation(); say(event.defaultPrevented)'>kept to itself</a>
    <button style='top: 520px' onclick='send()'>send</button>
    <script>
        const say = text => { document.title = text; };
        const made = () => {
            // This is how websites save something that they made themselves.
            const link = document.createElement('a');
            const address = URL.createObjectURL(new Blob(['a,b'], { type: 'text/csv' }));
            Object.assign(link, { href: address, download: 'made.csv' });
            say('download' in link);
            link.click();
            URL.revokeObjectURL(address);
        };
        const copy = () => navigator.clipboard.writeText('new way').then(() => say('copied'));
        const copyField = () => {
            field.select();
            say(`${document.queryCommandSupported('copy')} ${document.execCommand('copy')}`);
        };
        const read = () => navigator.clipboard.readText().then(say, error => say(error.name));
        const send = async () => {
            const [file] = files.files;
            const post = { method: 'POST', body: file };
            const request = new XMLHttpRequest();
            request.open('POST', '/echo');
            const answered = new Promise(done => { request.onload = done; });
            request.send(file);
            navigator.sendBeacon('/echo', file);
            const form = new FormData();
            form.append('file', file);
            const answers = [
                fetch('/echo', post),
                fetch(new Request('/echo', post)),
                fetch('/echo', { method: 'POST', body: file.slice(3) }),
                fetch('/echo', { method: 'POST', body: form }),
            ];
            const texts = await Promise.all(answers.map(async answer => (await answer).text()));
            await answered;
            say(`${texts.slice(0, 3)},${texts[3].includes('12345')},${request.responseText}`);
        };
        target.oninput = () => say(`pasted ${target.value}`);
        files.onchange = () => say([...files.files].map(file => file.name + file.size));
        color.onchange = () => say(color.value);
        document.onfullscreenchange = () => say(`full ${!!document.fullscreenElement}`);
        document.documentElement.requestFullscreen().catch(() => {});
        files.click();
        open('/other');
    </script>
    <iframe style='top: 560px' sandbox='allow-scripts' src='/frame'></iframe>";

/// Something in the page from another website, which offers a file in the name of the page.
const FRAME: &str = "<!DOCTYPE html><script>
        const page = document.referrer;
        const file = { address: page + 'plain', name: 'wrong.txt', page };
        console.debug('hedgewren-file:' + JSON.stringify(file));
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
            let mut reader = BufReader::new(&stream);
            let lines = reader.by_ref().lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let mut sent = String::new();
            let (kind, body) = match request.first().and_then(|line| line.split(' ').nth(1)) {
                Some("/") => ("text/html", PAGE),
                Some("/other") => ("text/html", "<title>other</title>"),
                Some("/frame") => ("text/html", FRAME),
                Some("/echo") => {
                    let header = |name| request.iter().find_map(|line| line.strip_prefix(name));
                    let length = header("Content-Length: ").or(header("content-length: "));
                    let length = length.map_or(0, |length| length.parse().unwrap());
                    let _ = reader.take(length).read_to_string(&mut sent);
                    ("text/plain", &*sent)
                }
                _ => ("text/plain", "only text"),
            };
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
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
    let address = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let page = engine.open(address.clone(), &surface, 1.0);
    page.resize(SIZE);
    page.show();

    let events = RefCell::new(Vec::new());
    let work = || {
        engine.work();
        for event in page.take_events() {
            match event {
                PageEvent::NewFrame => _ = page.paint(),
                PageEvent::Changed | PageEvent::CursorChanged | PageEvent::Leaving(_) => {}
                PageEvent::Requested { .. } | PageEvent::Icon { .. } => {}
                event => events.borrow_mut().push(event),
            }
        }
        let _ = wakeups.recv_timeout(Duration::from_millis(16));
    };
    let wait_until = |what: &str, done: &dyn Fn() -> bool| {
        let end = Instant::now() + TIME_LIMIT;
        while !done() {
            assert!(Instant::now() < end, "{what}: {:?}", page.title());
            work();
        }
    };
    let expect = |title: &str| wait_until(title, &|| page.title().as_deref() == Some(title));
    let next = |what: &str, is_it: &dyn Fn(&PageEvent) -> bool| {
        wait_until(what, &|| events.borrow().iter().any(is_it));
        let index = events.borrow().iter().position(is_it).unwrap();
        events.borrow_mut().remove(index)
    };
    let place = |row: usize| (10.0, row as f32 * ROW + 10.0);
    let press = |row: usize, button: MouseButton| {
        page.pointer_moved(place(row));
        page.mouse_button(button, ElementState::Pressed, place(row));
        page.mouse_button(button, ElementState::Released, place(row));
    };
    let click = |row: usize| press(row, MouseButton::Left);
    let next_file = |name: &str, text: &str| {
        let event = next(name, &|event| matches!(event, PageEvent::File { .. }));
        let PageEvent::File { download, in_tab } = event else { unreachable!() };
        wait_until(name, &|| download.progress().0 != Progress::Arriving);
        assert_eq!((download.progress().0, in_tab), (Progress::Complete, false), "{name}");
        assert_eq!(download.name(), name);
        assert_eq!(download.read(100).unwrap(), text.as_bytes());
    };

    // Without a click, the page got nothing of what it asked for at the start.
    next("the page loads", &|event| matches!(event, PageEvent::Loaded));
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        work();
    }
    let kinds: Vec<_> = events.borrow().iter().map(std::mem::discriminant).collect();
    assert!(kinds.is_empty(), "the page did something by itself: {kinds:?}");

    click(0);
    next_file("mine.txt", "only text");
    click(1);
    expect("stopped");
    click(12);
    expect("false");
    next_file("kept.txt", "only text");
    click(2);
    // The page threw it away right after the click.
    next_file("made.csv", "a,b");
    expect("true");
    let errand = |path: &str, is_picture| Errand {
        address: address.join(path).unwrap(),
        page: Some(address.clone()),
        is_picture,
        name: None,
    };
    let page_file = page.fetch(errand("/other", false)).unwrap();
    wait_until("a page as a file", &|| page_file.progress().0 == Progress::Complete);
    assert_eq!(page_file.read(100).unwrap(), b"<title>other</title>");
    println!("test files_can_be_saved ... ok");

    press(3, MouseButton::Middle);
    let opened = next("a new page", &|event| matches!(event, PageEvent::Opened(_)));
    let PageEvent::Opened(opened) = opened else { unreachable!() };
    wait_until("the new page loads", &|| {
        opened.take_events();
        opened.title().as_deref() == Some("other")
    });
    assert_eq!(page.address(), Some(address.clone()));
    drop(opened);
    println!("test a_link_opens_behind_the_page ... ok");

    // An agent has a clipboard of its own, so this leaves the one of the computer alone.
    let paste = |text: &str| {
        page.click(place(7), 1);
        page.press("Control+a");
        page.press("Control+v");
        expect(&format!("pasted {text}"));
    };
    page.click(place(4), 1);
    expect("copied");
    paste("new way");
    page.click(place(5), 1);
    expect("true true");
    paste("old way");
    click(11);
    expect("NotAllowedError");
    println!("test copy_buttons_work ... ok");

    let chosen = ["one.txt", "two.txt"].map(|name| folder.path().join(name));
    chosen.iter().for_each(|file| std::fs::write(file, "12345").unwrap());
    let is_control = |event: &PageEvent| {
        matches!(event, PageEvent::Control(Control::FilePicker(_) | Control::ColorPicker(_)))
    };
    click(8);
    let picker = next("a question for files", &is_control);
    let PageEvent::Control(Control::FilePicker(mut picker)) = picker else { panic!() };
    assert!(picker.allow_select_multiple() && picker.filter_patterns().is_empty());
    picker.select(&chosen);
    picker.submit();
    expect("one.txt5,two.txt5");
    // Servo ends the page when it sends a file in most of these ways.
    click(13);
    expect("12345,12345,45,true,12345");
    click(9);
    let picker = next("a question for a colour", &is_control);
    let PageEvent::Control(Control::ColorPicker(mut picker)) = picker else { panic!() };
    picker.select(Some(RgbColor { red: 1, green: 2, blue: 255 }));
    picker.submit();
    expect("#0102ff");
    println!("test a_page_gets_what_someone_chooses ... ok");

    let is_full =
        |full| move |event: &PageEvent| matches!(event, PageEvent::FullScreen(is) if *is == full);
    click(10);
    next("the whole screen", &is_full(true));
    expect("full true");
    page.leave_full_screen();
    next("the end of it", &is_full(false));
    expect("full false");
    println!("test a_page_can_fill_the_screen ... ok");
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
