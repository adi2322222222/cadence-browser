//! The icons of websites: they have the colours that the page asks for, also when it is night, and
//! the shape of their mask.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use hedgewren_core::{Request, Url, Verdict};
use hedgewren_engine::{Engine, EventLoopWaker, Surface};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton};

const TIME_LIMIT: Duration = Duration::from_secs(20);
const SIZE: PhysicalSize<u32> = PhysicalSize::new(400, 240);

/// How bright these colours are, as `Page::brightness` measures it.
const BLACK: f32 = 0.0;
const BLUE: f32 = 0.1;
const RED: f32 = 0.3;
const LIME: f32 = 0.6;
const WHITE: f32 = 1.0;

/// One point of the green that the drawings call lime, as a PNG.
const GREEN: &[u8] = b"\
    \x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x01\
    \x00\x00\x00\x01\x08\x02\x00\x00\x00\x90\x77\x53\xde\x00\x00\x00\x0c\x49\x44\x41\
    \x54\x78\x9c\x63\x60\xf8\xcf\x00\x00\x02\x02\x01\x00\x7b\x09\x81\x78\x00\x00\x00\
    \x00\x49\x45\x4e\x44\xae\x42\x60\x82";

/// Each row and each drawing in it is 40 pixels wide and high.
const PAGE: &str = "<!DOCTYPE html><style>
    :root { --brand: red; color-scheme: light dark }
    body { margin: 0; background: white; color: black }
    @media (prefers-color-scheme: dark) { body { background: black; color: white } }
    div { display: flex; height: 40px }
    svg, i { width: 40px; height: 40px }
    i { display: block; background: currentColor }
    .styled { fill: var(--brand) }
    .far { fill: url(#far) }
    .chosen { color: lime }
    .hidden, .chosen .gone { display: none }
    .blue { color: blue }
    .half { mask: url('data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" \
        viewBox=\"0 0 2 2\"><path d=\"M0 0h1v2H0z\"/></svg>') 0 0 / 40px 40px }
    .fade { mask-image: linear-gradient(90deg, black 50%, transparent 0) }
    .missing { mask-image: url(data:image/png;base64,AAAA) }
    .frame { box-sizing: border-box; padding: 10px; mask-composite: exclude;
        mask-image: linear-gradient(black, black), linear-gradient(black, black);
        mask-clip: content-box, border-box }
    .words { font: bold 50px sans-serif; fill: currentColor }
    .group { opacity: .999; filter: brightness(1) }
</style>
<svg style='display: none'><symbol id=box viewBox='0 0 8 8'>
    <path d='M0 0h8v8H0z' fill=currentColor /></symbol>
    <symbol id=other viewBox='0 0 8 8'><use href='#box'/></symbol></svg>
<div><svg viewBox='0 0 8 8' fill=currentColor><path d='M0 0h8v8H0z'/><a:note a:b=c></a:note></svg
    ><svg viewBox='0 0 8 8' class=styled><path d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8'><path @click=no fill='var(--brand)' d='M0 0h8v8H0z'/></svg
    ><svg><use href='#box'/></svg
    ><svg viewBox='0 0 8 8'><g><path id=inside d='M0 0h8v8H0z' fill=lime /></g></svg
    ><svg viewBox='0 0 8 8' fill=currentColor><path class=blue d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8'><path fill=red d='M0 0h8v8H0z'/><path class=hidden d='M0 0h8v8H0z'/></svg
    ><svg><use xlink:href='#other'/></svg
    ><svg viewBox='0 0 8 8'><linearGradient id=red><stop stop-color=red /></linearGradient
        ><linearGradient id=same xlink:href='#red'/><path fill='url(#same)' d='M0 0h8v8H0z'/></svg
    ><svg><use href='#late'/></svg
    ></div>
<div><i class=half></i><i class=fade></i><i class=missing></i><i class=frame></i
    ><i class='half group'><i class='fade blue'></i></i></div>
<div id=live><svg viewBox='0 0 8 8' fill=currentColor><path d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8' fill=currentColor><path d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8' fill=currentColor><path d='M0 0h8v8H0z'/><path class=gone fill=red d='M0 0h8v8H0z'/></svg
    ></div>
<div class=words><svg><text y=38>MM</text></svg><svg><text x=1 y=38>MM</text></svg></div>
<svg width=0 height=0 style='position: absolute'><linearGradient id=far><stop stop-color=lime />
    </linearGradient><radialGradient id=farther xlink:href='#far'/><clipPath id=cut>
    <path d='M0 0h4v8H0z'/></clipPath></svg>
<div class=shared><svg viewBox='0 0 8 8'><path fill='url(#far)' d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8' class=far><path d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8'><path fill='url(\"#farther\")' d='M0 0h8v8H0z'/></svg
    ><svg viewBox='0 0 8 8'><path fill=red clip-path='url(#cut)' d='M0 0h8v8H0z'/></svg
    ><svg width=40 height=40><defs><clipPath id=side><path d='M0 0h20v40H0z'/></clipPath></defs
        ><svg><g><image href='green.png' width=40 height=40 preserveAspectRatio=none
        clip-path='url(#side)'/></g></svg></svg
    ><svg viewBox='0 0 8 8'><g clip-path='url(#cut)'><foreignObject x=-4 width=12 height=8
        transform='translate(2)'><div style='width: 100%; height: 100%;
        background: conic-gradient(lime 50%, red 0)'></div></foreignObject></g></svg
    ><svg viewBox='0 0 8 8'><foreignObject width=8 height=8><p style='height: 100%; margin: 0;
        background: var(--brand)'></p></foreignObject></svg
    ><svg viewBox='0 0 8 8'><path fill=lime d='M0 0h8v8H0z'/><foreignObject width=8 height=8>
        <p style='height: 100%; margin: 0; background: red'>Words</p></foreignObject></svg
    ></div>
<template><svg style='display: none'><symbol id=late viewBox='0 0 8 8'><path fill=lime
    d='M0 0h8v8H0z'/></symbol></svg></template>
<div><canvas width=40 height=40></canvas><canvas width=40 height=40></canvas
    ><canvas width=40 height=40></canvas></div>
<script>
    // Colours that go around a point, as dials have them. Each starts somewhere else.
    const around = [
        [Math.PI / 2, ['black', 0], ['black', .5], ['white', .5]],
        [-Math.PI / 2, ['black', 0], ['black', .5], ['white', .5]],
        [-7, ['lime', .25], ['lime', .75]],
    ];
    document.querySelectorAll('canvas').forEach((canvas, i) => {
        const context = canvas.getContext('2d'), [angle, ...stops] = around[i];
        const colors = context.createConicGradient(angle, 20, 20);
        stops.forEach(([color, offset]) => colors.addColorStop(offset, color));
        context.fillStyle = colors;
        context.fillRect(0, 0, 40, 40);
    });
    const steps = [
        // The three have the same source, or nearly. When one goes, the others stay.
        () => { live.children[0].remove(); live.children[1].classList.add('chosen'); },
        // An icon that comes back is the same as before.
        () => { live.append(live.children[0]); live.children[0].classList.remove('chosen'); },
        () => { document.documentElement.style.setProperty('--brand', 'blue'); },
        // Only something inside of the icon changes.
        () => { inside.setAttribute('d', 'M0 0h4v8H0z'); },
        () => {
            const part = document.createElementNS('http://www.w3.org/2000/svg', 'path');
            part.setAttribute('d', 'M4 0h4v8H4z');
            part.style.fill = 'red';
            inside.after(part);
        },
        // The drawing that an icon shows a part of comes later.
        () => { document.body.append(document.querySelector('template').content); },
    ];
    onclick = () => { steps.shift()(); document.title = steps.length; };
    document.title = 'ready';
</script>";

fn main() {
    if let Some(token) = hedgewren_engine::page_process_token(std::env::args()) {
        hedgewren_sandbox::enter_page_process(|| hedgewren_engine::run_page_process(token));
    }

    let folder = tempfile::tempdir().unwrap();
    let (sender, wakeups) = sync_channel(1);
    let engine = Engine::start(
        Box::new(Waker(sender)),
        folder.path(),
        Arc::new(|_: &Request| Verdict::Allow),
    );
    let surface = Surface::offscreen(SIZE).unwrap();
    let page = engine.open(serve(), &surface, 1.0);
    page.resize(SIZE);
    page.show();
    // Waits until this is true for the halves of the first drawings in a row.
    let wait_until = |what: &str, row: usize, count: usize, is_right: &dyn Fn(&[f32]) -> bool| {
        let end = Instant::now() + TIME_LIMIT;
        loop {
            engine.work();
            page.take_events();
            // Each time it presents a picture, the one before comes back. So it draws both.
            for _ in 0..2 {
                page.show();
                page.paint();
            }
            let halves = page.brightness(20, 6).unwrap();
            let seen = &halves[row * 20..][..count * 2];
            if is_right(seen) {
                break;
            }
            assert!(Instant::now() < end, "{what}: {seen:?}");
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };
    // Waits until the left and the right half of each drawing in a row look like this.
    let expect = |what: &str, row: usize, wanted: &[(f32, f32)]| {
        let what = format!("{what}: expected {wanted:?}");
        let halves: Vec<_> = wanted.iter().flat_map(|&(left, right)| [left, right]).collect();
        wait_until(&what, row, wanted.len(), &|seen| {
            seen.iter().zip(&halves).all(|(seen, wanted)| (seen - wanted).abs() < 0.04)
        });
    };
    let click = || {
        for state in [ElementState::Pressed, ElementState::Released] {
            page.mouse_button(MouseButton::Left, state, (390.0, 190.0));
        }
    };
    let all = |color: f32| (color, color);

    // `ink` is the colour of the text, and `paper` the one behind it.
    let look = |ink: f32, paper: f32| {
        let own = [RED, RED, ink, LIME, BLUE, RED, ink, RED, paper];
        let colors: Vec<_> = [ink].into_iter().chain(own).map(all).collect();
        expect("colours", 0, &colors);
        // The frame is 10 pixels wide, so a quarter of it is empty.
        let frame = all(ink * 0.75 + paper * 0.25);
        let masked = [(ink, paper), (ink, paper), all(paper), frame, (BLUE, paper)];
        expect("masks", 1, &masked);
        expect("a hidden part", 2, &[all(ink), all(ink), all(RED)]);
        // A gradient, one that takes it over, and a clip, all from a drawing that nobody sees. Then
        // a picture of another file, as dials have their colours, cut to its left half. Then boxes
        // of the page: the logo of Google has such colours. One with words is left out.
        let shared = [all(LIME), all(LIME), all(LIME), (RED, paper), (LIME, paper)];
        let boxes = [(RED, paper), all(RED), all(LIME)];
        expect("parts of other drawings, files, and the page", 4, &[&shared[..], &boxes].concat());
        // Nobody knows how a font looks here, but there is something.
        wait_until("words", 3, 2, &|seen| seen.iter().all(|seen| (seen - paper).abs() > 0.1));
        expect("colours around a point", 5, &[(BLACK, WHITE), (WHITE, BLACK), all(LIME)]);
    };
    look(BLACK, WHITE);
    page.set_night(true);
    look(WHITE, BLACK);
    println!("test icons_have_the_colours_and_the_shape_that_websites_want ... ok");

    click();
    expect("one icon less", 2, &[all(WHITE), all(LIME), all(BLACK)]);
    click();
    expect("an icon that comes back", 2, &[all(RED), all(WHITE), all(BLACK)]);
    click();
    let colors = [WHITE, BLUE, BLUE, WHITE, LIME, BLUE, RED, WHITE, RED, BLACK];
    expect("a variable", 0, &colors.map(all));
    let shared = [all(LIME), all(LIME), all(LIME), (RED, BLACK), (LIME, BLACK)];
    let boxes = [(RED, BLACK), all(BLUE), all(LIME)];
    expect("a variable in a box", 4, &[&shared[..], &boxes].concat());
    click();
    let mut colors = colors.map(all);
    colors[4] = (LIME, BLACK);
    expect("another shape", 0, &colors);
    click();
    colors[4] = (LIME, RED);
    expect("another part", 0, &colors);
    click();
    colors[9] = all(LIME);
    expect("a part that comes later", 0, &colors);
    println!("test icons_change_with_their_page ... ok");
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

fn serve() -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            if request.first().is_some_and(|line| line.starts_with("GET /green.png ")) {
                let length = GREEN.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {length}\r\n\
                     Connection: close\r\n\r\n"
                )
                .and_then(|()| stream.write_all(GREEN));
                continue;
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
        }
    });
    Url::parse(&address).unwrap()
}
