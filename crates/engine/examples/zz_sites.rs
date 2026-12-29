//! zz_sites <folder for pictures> <file with addresses> <part> <parts>: plays what is on real websites.
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Form, Outcome, Page, Surface};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

const SIZE: PhysicalSize<u32> = PhysicalSize::new(1280, 800);
const STATE: &str = r"
    const all = [];
    const look = root => { for (const e of root.querySelectorAll('*')) {
        if (e instanceof HTMLMediaElement) all.push(e);
        if (e.shadowRoot) look(e.shadowRoot);
    } };
    look(document);
    const box = e => { const b = e.getBoundingClientRect(); return [b.x, b.y, b.width, b.height].map(Math.round); };
    const chosen = `@@@` && document.querySelector(`@@@`);
    return JSON.stringify({ chosen: chosen ? { box: box(chosen) } : 0, title: document.title, mse: typeof MediaSource, frames: [...document.querySelectorAll('iframe')].map(f => f.src.slice(0, 100)).filter(Boolean).slice(0, 6),
      media: all.slice(0, 6).map(e => ({ kind: e.localName, src: (e.currentSrc || e.src).slice(0, 120), ready: e.readyState, net: e.networkState, at: e.currentTime, of: String(e.duration), paused: e.paused, muted: e.muted, error: e.error && e.error.code + ' ' + e.error.message, size: [e.videoWidth, e.videoHeight], box: box(e),
        buffered: Array.from({ length: e.buffered.length }, (_, i) => [e.buffered.start(i), e.buffered.end(i)]), quality: e.getVideoPlaybackQuality ? [e.getVideoPlaybackQuality().totalVideoFrames, e.getVideoPlaybackQuality().droppedVideoFrames] : null })) }, null, 1);
";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [folder, list, part, parts] = &arguments[..] else { panic!("four arguments") };
    let (part, parts): (usize, usize) = (part.parse().unwrap(), parts.parse().unwrap());
    let own = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine =
        Engine::start(Box::new(Waker(sender)), own.path(), Arc::new(|_: &Request| Verdict::Allow));
    let surface = Surface::offscreen(SIZE).unwrap();
    let wait = |page: &Page, seconds: u64| {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            engine.work();
            page.take_events();
            page.paint();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    let state = |page: &Page, chosen: &str| -> String {
        let (script, _start) = page.run_script(&STATE.replace("@@@", chosen), Form::Commands);
        let mut last = "never tried";
        for _ in 0..20 {
            wait(page, 1);
            let answer = page.look_at_script(&script);
            let end = Instant::now() + Duration::from_secs(5);
            let outcome = loop {
                engine.work();
                match answer.take() {
                    Some(outcome) => break outcome.ok(),
                    None if Instant::now() > end => break None,
                    None => std::thread::sleep(Duration::from_millis(5)),
                }
            };
            match outcome {
                Some(Outcome::Text(text)) => return text,
                Some(Outcome::Waiting) => last = "it waits",
                None => last = "it hangs",
                Some(other) => return format!("{other:?}"),
            }
        }
        format!("no answer: {last}")
    };
    let list = std::fs::read_to_string(list).unwrap();
    for (number, address) in list.lines().filter(|line| !line.is_empty()).enumerate() {
        if number % parts != part {
            continue;
        }
        println!("==== {number} {address}");
        let (address, chosen) = address.split_once(' ').unwrap_or((address, ""));
        let page = engine.open(Url::parse(address).unwrap(), &surface, 1.0);
        page.resize(SIZE);
        page.show();
        page.keep_logs(true);
        let look = |name: &str| {
            if let Some(picture) = page.look() {
                picture.save(format!("{folder}/{number}-{name}.png")).unwrap();
            }
        };
        wait(&page, 15);
        look("first");
        let first = state(&page, chosen);
        println!("-- first\n{first}");
        // The middle of the first film that has a size.
        let numbers = |line: &str| -> Vec<f32> {
            line.split(|c: char| !c.is_ascii_digit() && c != '-')
                .filter_map(|n| n.parse().ok())
                .collect()
        };
        let place = first.split("\"box\":").skip(1).filter_map(|rest| {
            let all = numbers(rest.split(']').next()?);
            (all.len() == 4 && all[2] > 40.0 && all[3] > 20.0)
                .then(|| (all[0] + all[2] / 2.0, all[1] + all[3] / 2.0))
        });
        let at = place.into_iter().find(|at| at.1 > 0.0 && at.1 < 800.0).unwrap_or((640.0, 400.0));
        for line in page.console().lines.iter().take(250) {
            println!("  1 {}: {}", line.level, line.text.chars().take(200).collect::<String>());
        }
        // A script of an agent fences the page in, so it starts afresh.
        page.reload();
        wait(&page, 15);
        page.pointer_moved(at);
        page.mouse_button(MouseButton::Left, ElementState::Pressed, at);
        page.mouse_button(MouseButton::Left, ElementState::Released, at);
        wait(&page, 10);
        look("clicked");
        println!("sounding {} after a click at {at:?}", page.is_sounding());
        println!("-- then\n{}", state(&page, chosen));
        wait(&page, 5);
        look("later");
        println!("-- later\n{}", state(&page, chosen));
        let files: String =
            page.files().files.iter().map(|file| format!("{}\n", file.address)).collect();
        std::fs::write(format!("{folder}/{number}.txt"), files).unwrap();
        for line in page.console().lines.iter().filter(|line| line.level != "log").take(250) {
            println!("  {}: {}", line.level, line.text.chars().take(300).collect::<String>());
        }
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
