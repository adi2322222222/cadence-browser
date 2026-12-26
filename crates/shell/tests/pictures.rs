//! Pictures and films of pages for agents, and dragging.
//!
//! As in `agent.rs`, nothing is tested without a screen.

mod common;

use std::fs;
use std::io::Cursor;
use std::time::{Duration, Instant};

use common::agent::{Agent, Reply, agent};
use common::{Site, page, path};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, RgbaImage};
use serde_json::{Value, json};

/// Opens a clean page for all further calls.
fn open_clean(agent: &mut Agent, address: &str) -> Reply {
    let opened = agent.call("open_page", json!({ "address": address, "clean": true, "tab": null }));
    assert!(!opened.failed, "{}", opened.text);
    agent.tab = opened.tab();
    opened
}

fn picture(reply: &Reply) -> &RgbaImage {
    assert!(!reply.failed, "{}", reply.text);
    reply.picture.as_ref().unwrap_or_else(|| panic!("no picture: {}", reply.text))
}

/// The file that an answer tells about.
fn file(reply: &Reply) -> Vec<u8> {
    let (_, place) = reply.text.split_once("in this file: ").unwrap_or_else(|| {
        panic!("no file: {}", reply.text);
    });
    fs::read(place.lines().next().unwrap()).unwrap()
}

/// The colour in the middle of a line of a picture, without small mistakes.
fn colour(picture: &RgbaImage, line: u32) -> [u8; 3] {
    let [red, green, blue, _] = picture.get_pixel(picture.width() / 2, line).0;
    [red, green, blue].map(|part| (part.saturating_add(8) / 16).saturating_mul(16).min(240))
}

/// The colour of the block with this number.
fn shade(number: u32) -> [u8; 3] {
    [16 * (number % 14) as u8, 160, 240 - 16 * (number % 14) as u8]
}

/// Blocks of 400 pixels below each other, each with a colour of its own.
fn blocks(count: u32) -> String {
    let block = |number| {
        let [red, green, blue] = shade(number);
        format!("<div style='height: 400px; background: rgb({red}, {green}, {blue})'></div>")
    };
    (0..count).map(block).collect()
}

/// Every block is there once, at its place, from this line on.
fn check_blocks(picture: &RgbaImage, count: u32, start: u32) {
    for number in 0..count {
        for line in [70, 200, 330] {
            let line = start + 400 * number + line;
            assert_eq!(colour(picture, line), shade(number), "line {line}");
        }
    }
}

#[test]
fn a_page_of_five_screens_is_one_picture() {
    // The bar at the top and the button at the bottom don't scroll.
    let site = Site::answering(|_| {
        page(&format!(
            "<style>body {{ margin: 0 }} b {{ position: fixed; left: 0; right: 0; height: 40px;
             background: rgb(240, 0, 0) }}</style><b style='top: 0'></b><b style='bottom: 0'></b>
             {}<p style='margin: 0'>The end</p>",
            blocks(10)
        ))
    });
    let mut agent = agent!(&json!({}), None);
    for is_clean in [true, false] {
        let address = site.address();
        if is_clean {
            open_clean(&mut agent, &address);
            agent.call("run_script", json!({ "code": "scrollTo(0, 1000)" }));
        } else {
            agent.tab = Value::Null;
            agent.open(&address);
        }
        let start = Instant::now();
        let reply = agent.call("take_screenshot", json!({ "area": "page" }));
        println!("the picture took {:?}", start.elapsed());
        let whole = image::load_from_memory(&file(&reply)).unwrap().into_rgba8();
        assert!((4000..4100).contains(&whole.height()), "{:?}", whole.dimensions());
        let small = picture(&reply);
        assert!(reply.text.contains("cut into 2 columns"), "{}", reply.text);
        assert!(small.width() <= 1568 && small.height() <= 1568, "{:?}", small.dimensions());
        check_blocks(&whole, 10, 0);
        // What doesn't scroll is there once, at the top and at the bottom.
        let red = (0..whole.height()).filter(|line| colour(&whole, *line) == [240, 0, 0]);
        let red: Vec<_> = red.collect();
        assert_eq!(red.len(), 80);
        assert!(red[39] == 39 && red[40] == whole.height() - 40, "{red:?}");
        if is_clean {
            // The page is again where it was.
            let place = agent.call("run_script", json!({ "code": "scrollY" }));
            assert!(place.text.contains("\n1000\n"), "{}", place.text);
        }

        // Only what is in sight can be clicked by its place.
        let click = agent.call("click", json!({ "x": 5, "y": 5 }));
        assert!(click.failed && click.text.contains("visible part"), "{}", click.text);
        picture(&agent.call("take_screenshot", json!({})));
        assert!(!agent.call("click", json!({ "x": 5, "y": 5 })).failed);
    }
}

#[test]
fn a_part_that_scrolls_is_one_picture() {
    let site = Site::answering(|_| {
        page(&format!(
            "<style>body {{ margin: 0; height: 100vh; overflow: hidden; display: flex }}
             nav {{ width: 200px; background: rgb(240, 0, 0) }}
             main {{ flex: 1; overflow: auto; height: 100% }}</style>
             <nav>Menu</nav><main>{}<canvas width=300 height=1200 style='display: block'></canvas>
             </main><script>const pen = document.querySelector('canvas').getContext('2d');
             for (let part = 0; part < 3; part++) {{
                 pen.fillStyle = `rgb(${{16 * part}}, 160, ${{240 - 16 * part}})`;
                 pen.fillRect(0, 400 * part, 300, 400);
             }}</script>",
            blocks(5)
        ))
    });
    let mut agent = agent!(&json!({}), None);
    let opened = open_clean(&mut agent, &site.address());
    let reply = agent.call("take_screenshot", json!({ "area": "page" }));
    assert!(reply.text.contains("only the part of the page that scrolls"), "{}", reply.text);
    let whole = image::load_from_memory(&file(&reply)).unwrap().into_rgba8();
    assert_eq!(whole.dimensions(), (1080, 3200));
    check_blocks(&whole, 5, 0);

    // One element, which is higher than the window and far down.
    let drawing = opened.reference("drawing");
    let reply = agent.call("take_screenshot", json!({ "ref": drawing }));
    assert_eq!(picture(&reply).dimensions(), (300, 1200));
    check_blocks(picture(&reply), 3, 0);
    let gone = agent.call("take_screenshot", json!({ "ref": "e9999" }));
    assert!(gone.failed && gone.text.contains("e9999 is not in this page"), "{}", gone.text);
}

#[test]
fn labels_show_what_can_be_clicked() {
    let site = Site::answering(|_| {
        page(
            "<style>button { position: absolute; width: 100px; height: 40px; left: 200px }</style>
             <button style='top: 100px'>One</button><button style='top: 1200px'>Two</button>
             <p style='height: 1300px'>Text",
        )
    });
    let mut agent = agent!(&json!({}), None);
    open_clean(&mut agent, &site.address());
    let without = agent.call("take_screenshot", json!({ "area": "page" }));
    let with = agent.call("take_screenshot", json!({ "area": "page", "labels": true }));
    assert!(with.text.contains("references"), "{}", with.text);
    let [without, with] = [without, with].map(|reply| picture(&reply).clone());
    assert_eq!(without.dimensions(), with.dimensions());
    let is_new = |x, y| without.get_pixel(x, y) != with.get_pixel(x, y);
    let lines: Vec<_> = (0..with.height()).filter(|y| (150..350).any(|x| is_new(x, *y))).collect();
    // Around each of the two, and nowhere else.
    let near = |line: &u32| (80..145).contains(line) || (1180..1245).contains(line);
    assert!(lines.iter().all(near), "{lines:?}");
    for top in [100, 1200] {
        assert!(lines.contains(&top) && lines.contains(&(top + 39)), "{lines:?}");
    }
    assert!(!(0..with.height()).any(|y| is_new(100, y) || is_new(400, y)));
}

#[test]
fn a_page_that_is_never_ready_has_a_picture_too() {
    let site = Site::answering(|request| {
        if path(request) == "/slow" {
            std::thread::sleep(Duration::from_secs(40));
        }
        page(&format!(
            "<body style='margin: 0'>{}<p id=late>Text</p><script>setTimeout(() => {{
                 const font = document.createElement('style');
                 font.textContent = '@font-face {{ font-family: late; src: url(/slow) }}'
                     + '#late {{ font-family: late }}';
                 document.head.append(font);
             }}, 300)</script>",
            blocks(3)
        ))
    });
    let mut agent = agent!(&json!({}), None);
    open_clean(&mut agent, &site.address());
    agent.call("wait_for", json!({ "seconds": 1 }));
    let start = Instant::now();
    let reply = agent.call("take_screenshot", json!({ "area": "page" }));
    assert!(reply.text.contains("can be missing here"), "{}", reply.text);
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    check_blocks(picture(&reply), 3, 0);
}

#[test]
fn a_film_shows_what_moves() {
    let site = Site::answering(|_| {
        page(
            "<style>body { margin: 0; height: 100vh }</style><button>Go</button><script>
             document.querySelector('button').onclick = () => {
                 let part = 0;
                 const timer = setInterval(() => {
                     document.body.style.background = `rgb(0, ${++part * 40}, 0)`;
                     if (part === 5) clearInterval(timer);
                 }, 250);
             }</script>",
        )
    });
    let mut agent = agent!(&json!({}), None);
    for is_clean in [true, false] {
        agent.tab = Value::Null;
        let opened = match is_clean {
            true => open_clean(&mut agent, &site.address()),
            false => agent.open(&site.address()),
        };
        let still = agent.call("record_page", json!({ "seconds": 1 }));
        assert!(still.text.contains("Nothing moved in 1.0 seconds"), "{}", still.text);
        assert_eq!(picture(&still).width(), 640);

        let go = json!([{ "do": "click", "ref": opened.reference("Go") }]);
        let start = Instant::now();
        let film = agent.call("record_page", json!({ "seconds": 2, "steps": go }));
        let time = start.elapsed();
        assert!((2..6).contains(&time.as_secs()), "{time:?}");
        let pictures = GifDecoder::new(Cursor::new(file(&film))).unwrap().into_frames();
        let pictures = pictures.collect_frames().unwrap();
        let green = |picture: &image::Frame| picture.buffer().get_pixel(600, 300).0[1];
        let mut greens: Vec<_> = pictures.iter().map(green).collect();
        // The button also looks different under the pointer.
        greens.dedup();
        let wanted = [255, 40, 80, 120, 160, 200];
        let is_right = greens.iter().zip(&wanted).all(|(one, other)| one.abs_diff(*other) < 12);
        assert!(is_right && greens.len() == wanted.len(), "{greens:?}");
        assert!(film.text.contains(&format!("{} pictures that differ", pictures.len())));
        assert!(picture(&film).width() > 1000);
    }

    let go = json!([{ "do": "nothing" }]);
    let wrong = agent.call("record_page", json!({ "steps": go }));
    assert!(wrong.failed && wrong.text.contains("step 1"), "{}", wrong.text);
}

#[test]
fn an_agent_can_drag_and_open_menus() {
    let site = Site::answering(|_| {
        page(
            "<style>div, li { width: 200px; height: 40px }</style>
             <div role=slider id=slider>Volume</div><div role=button id=end>Loud</div><p id=out>Quiet</p>
             <ul><li draggable=true role=option>Milk</li></ul>
             <ul id=done><li role=option>Bread</li></ul>
             <div role=button id=menu>More</div><script>
             let down = false;
             slider.onmousedown = () => down = true;
             document.onmousemove = ({ clientY }) => { if (down) out.textContent = `At ${clientY}`; };
             document.onmouseup = () => { if (down) out.textContent += ', let go'; down = false; };
             const milk = document.querySelector('[draggable]');
             milk.ondragstart = ({ dataTransfer }) => dataTransfer.setData('text/plain', 'milk');
             done.ondragover = event => event.preventDefault();
             done.ondrop = event => {
                 event.preventDefault();
                 done.append(milk);
                 out.textContent = `Got ${event.dataTransfer.getData('text')}`;
             };
             menu.oncontextmenu = event => {
                 event.preventDefault();
                 out.textContent = 'Rename it';
             };</script>",
        )
    });
    let mut agent = agent!(&json!({}), None);
    for is_clean in [true, false] {
        agent.tab = Value::Null;
        let opened = match is_clean {
            true => open_clean(&mut agent, &site.address()),
            false => agent.open(&site.address()),
        };
        let mut click = |name: &str, more: Value| {
            let mut arguments = json!({ "ref": opened.reference(name) });
            arguments.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            agent.call("click", arguments)
        };
        let to = |name: &str| json!({ "action": "drag", "to": opened.reference(name) });
        let slid = click("Volume", to("Loud"));
        assert!(slid.text.contains("At ") && slid.text.contains(", let go"), "{}", slid.text);
        let dropped = click("Milk", to("Bread"));
        assert!(dropped.text.contains("Got milk"), "{}", dropped.text);
        let menu = click("More", json!({ "action": "right_click" }));
        assert!(menu.text.contains("Rename it"), "{}", menu.text);
        let none = click("Bread", json!({ "action": "right_click" }));
        assert!(none.text.contains("no menu of its own"), "{}", none.text);

        let wrong = click("Milk", json!({ "action": "drag" }));
        assert!(wrong.failed && wrong.text.contains("Say where"), "{}", wrong.text);
        let wrong = click("Milk", json!({ "to": "e1" }));
        assert!(wrong.failed && wrong.text.contains("only for the action drag"), "{}", wrong.text);
    }
}

#[test]
fn only_reading_goes_with_pictures() {
    let site = Site::answering(|_| page("<button>Buy</button>"));
    let mut agent = agent!(&json!({ "acts": false }), None);
    let opened = agent.open(&site.address());
    picture(&agent.call("take_screenshot", json!({ "area": "page", "labels": true })));
    picture(&agent.call("record_page", json!({ "seconds": 1 })));
    let buy = json!([{ "do": "click", "ref": opened.reference("Buy") }]);
    let refused = agent.call("record_page", json!({ "steps": buy }));
    assert!(refused.failed && refused.text.contains("only read"), "{}", refused.text);
}

/// An agent can open the address of a frame that it can't read.
#[test]
fn a_frame_of_another_website_has_an_address() {
    let map = Site::at([127, 0, 0, 2], |_| page("Somewhere"));
    let place = map.address();
    let frame = format!("<iframe title=Map src='{place}map' width=300 height=200></iframe>");
    let site = Site::answering(move |_| page(&frame));
    let mut agent = agent!(&json!({}), None);
    let opened = agent.open(&site.address());
    let wanted = format!("[frame of another website: Map -> {place}map]");
    assert!(opened.text.contains(&wanted), "{}", opened.text);
}
