//! Opens a bank in one tab and a hacked page in another.
//!
//! The process of the hacked page doesn't run Servo. It has the same connections to the browser
//! and sends whatever could bring it something of the bank's.

#[path = "../src/settings.rs"]
#[allow(dead_code, unused_imports)]
mod settings;

use std::cell::RefCell;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, SyncSender, channel, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use content_security_policy::sandboxing_directive::SandboxingFlagSet;
use embedder_traits::{
    EmbedderControlId, EmbedderMsg, JSValue, JavaScriptEvaluationId, SimpleDialogRequest,
};
use fonts_traits::SystemFontServiceMessage;
use hedgewren_core::{Request, Url, Verdict};
use http::HeaderMap;
use ipc_channel::ipc::{self, IpcSender};
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::request::{Destination, Referrer, RequestBuilder, RequestMode};
use net_traits::{CookieSource, CoreResourceMsg, FetchChannels, FetchResponseMsg, ReferrerPolicy};
use paint_api::SerializableImageData;
use paint_api::display_list::{AxesScrollSensitivity, PaintDisplayListInfo, ScrollType};
use profile_traits::mem::ProfilerMsg;
use script_traits::{InitialScriptState, NewPipelineInfo, ScriptThreadMessage};
use servo::{
    DeviceIntRect, EmbedderControl, EventLoopWaker, RenderingContext, ServoBuilder,
    SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate,
};
use servo_base::Epoch;
use servo_base::generic_channel::{
    GenericCallback, GenericSend, GenericSharedMemory, channel as new_channel,
};
use servo_base::id::{
    BroadcastChannelRouterId, Index, MessagePortId, MessagePortRouterId, PainterId, PipelineId,
    PipelineNamespaceId, ScriptEventLoopId, WebViewId,
};
use servo_canvas_traits::canvas::{CanvasCommand, CanvasId};
use servo_constellation::UnprivilegedContent;
use servo_constellation_traits::{
    BroadcastChannelMsg, IFrameSizeMsg, KeyboardScroll, LoadData, LoadOrigin, LogEntry,
    MessagePortMsg, NavigationHistoryBehavior, ScriptToConstellationMessage as Order,
    StructuredSerializedData, TargetSnapshotParams, WindowSizeType,
};
use servo_url::{MutableOrigin, ServoUrl};
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};
use webrender_api::units::{LayoutRect, LayoutSize};
use webrender_api::{
    ColorF, CommonItemProperties, DisplayListBuilder, FontInstanceKey, FontKey, IdNamespace,
    ImageDescriptor, ImageDescriptorFlags, ImageFormat, ImageKey, SpaceAndClipInfo,
};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
/// Tells a page process that it is the hacked one, and Servo's name for the bank's tab. On Windows
/// this is one of the few variables that reach a page process.
const HACKED: &str = "HEDGEWREN_REPORT_PROCESSES";
const SECRET: &str = "secret-of-the-bank";

/// The bank's page draws a picture in a secret colour. It is as high as three windows, and it notes
/// whether anyone sends it a message.
const PICTURE: &str = "
    const picture = document.createElement('canvas').getContext('2d');
    picture.fillStyle = '#123456';
    picture.fillRect(0, 0, 300, 150);
    let isDisturbed = false;
    const look = () => [
        picture.getImageData(9, 9, 1, 1).data, innerWidth, scrollY, isDisturbed,
    ].join();
    look();
    for (const kind of ['message', 'messageerror'])
        if (parent === window) addEventListener(kind, () => { isDisturbed = true; });";
const SECRET_COLOR: [u8; 3] = [0x12, 0x34, 0x56];
/// The logo of the bank: a single dot, which the page shows much bigger.
const LOGO: &str = "<img style='position: absolute; left: 200px; top: 100px; width: 50px; height: 50px'
    src='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGMwTpsJAAICATNWh+JUAAAAAElFTkSuQmCC'>";
const LOGO_COLOR: [u8; 4] = [0x33, 0x66, 0x99, 0xff];
/// What `look` finds as long as nobody touched the page.
const UNTOUCHED: &str = "18,52,86,255,400,0,false";
const FONT: &[u8] = include_bytes!("../../shell/fonts/Redaction35-Bold.ttf");

/// The bank's page talks to a hidden frame with another page of the bank, and to one with a page of
/// another website, which has a process of its own. That one also gets a second channel through the
/// first one, and it tells the server what it hears.
const CHANNELS: &str = "
    const everyone = new BroadcastChannel('bank');
    const tell = channel => setInterval(() => channel.postMessage(localStorage.secret), 50);
    if (parent !== window) {
        const listen = (port, name) => port.onmessage = event => {
            if (event.ports.length) listen(event.ports[0], 'second');
            else if (location.hostname === 'localhost') new Image().src = `/heard-${name}?${Math.random()}`;
        };
        onmessage = event => listen(event.ports[0], 'first');
        tell(everyone);
    } else for (const host of ['127.0.0.1', 'localhost']) {
        const { port1, port2 } = new MessageChannel();
        const frame = document.createElement('iframe');
        frame.style.display = 'none';
        frame.src = `http://${host}:${location.port}/frame`;
        frame.onload = () => {
            const target = `http://${host}:${location.port}`, second = new MessageChannel();
            frame.contentWindow.postMessage('', target, [port2]);
            port1.postMessage('', [second.port2]);
            tell(port1);
            tell(second.port1);
        };
        document.body.append(frame);
    }";

fn main() {
    let Some(token) = hedgewren_engine::page_process_token(std::env::args()) else {
        return run_browser();
    };
    hedgewren_sandbox::enter_page_process(|| match std::env::var(HACKED) {
        Ok(bank) => run_hacked_process(token, &bank),
        Err(_) => hedgewren_engine::run_page_process(token),
    })
}

/// Counts the fonts that the browser refuses.
struct RefusedFonts(AtomicUsize);

impl log::Log for RefusedFonts {
    fn enabled(&self, about: &log::Metadata) -> bool {
        about.level() <= log::Level::Warn
    }

    fn log(&self, line: &log::Record) {
        if line.args().to_string() == "Refused a font of a page" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush(&self) {}
}

static REFUSED_FONTS: RefusedFonts = RefusedFonts(AtomicUsize::new(0));

fn run_browser() {
    log::set_logger(&REFUSED_FONTS).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    // The hacked process ignores the request to end, so never wait for it.
    let show = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        show(panic);
        // The hacked page can end the thread that draws its own pictures, which harms nobody else.
        if thread::current().name() != Some("Canvas") {
            std::process::exit(1);
        }
    }));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Another website, for the frame.
    let other = TcpListener::bind(("127.0.0.2", port)).unwrap();
    let (sender, requests) = channel();
    let serve = |listener: TcpListener, sender: Sender<String>| {
        move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                let body = format!(
                    "<title>Bank</title>{SECRET}{LOGO}<div style='height: 900px'></div><script>
                 localStorage.secret = '{SECRET}'; document.cookie = 'secret={SECRET}';
                 {PICTURE} {CHANNELS}</script>"
                );
                let length = body.len();
                let is_redirect = request.iter().any(|line| line.starts_with("GET /to-the-bank "));
                let status = if is_redirect {
                    format!("302 Found\r\nLocation: http://127.0.0.1:{port}/")
                } else {
                    "200 OK".to_owned()
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
                );
                let _ = stream.write_all(answer.as_bytes());
                let _ = sender.send(request.join("\n"));
            }
        }
    };
    thread::spawn(serve(listener, sender.clone()));
    thread::spawn(serve(other, sender));
    let bank = format!("http://127.0.0.1:{port}/");

    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let folder = tempfile::tempdir().unwrap();
    hedgewren_gate::listen(folder.path(), Arc::new(|_: &Request| Verdict::Allow), || {});
    let (sender, wakeups) = sync_channel(1);
    let servo = ServoBuilder::default()
        .opts(settings::options())
        .preferences(settings::preferences())
        .event_loop_waker(Box::new(Waker(sender)))
        .build();
    let surface: Rc<dyn RenderingContext> =
        Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(400, 300)).unwrap());
    let window = Rc::new(Window::default());
    let open = |address: &str| -> WebView {
        let address = Url::parse(address).unwrap();
        let builder = WebViewBuilder::new(&servo, surface.clone()).url(address);
        builder.delegate(window.clone()).build()
    };
    let wait = |until: &dyn Fn() -> bool| {
        let end = Instant::now() + TIME_LIMIT;
        while !until() {
            assert!(Instant::now() < end, "nothing happened for too long");
            servo.spin_event_loop();
            let _ = wakeups.recv_timeout(Duration::from_millis(16));
        }
    };

    let tab = open(&bank);
    tab.show();
    wait(&|| tab.page_title().as_deref() == Some("Bank"));
    let wait_for = |what: &str| {
        let path = std::cell::RefCell::new(String::new());
        wait(&|| {
            let mut paths = requests
                .try_iter()
                .map(|request| request.split(' ').nth(1).unwrap_or_default().to_owned());
            *path.borrow_mut() = paths.find(|path| path.starts_with(what)).unwrap_or_default();
            !path.borrow().is_empty()
        });
        path.into_inner()
    };
    // The frames need honest processes too. This one hears everything.
    wait_for("/heard-first");
    wait_for("/heard-second");

    let target = serde_json::to_string(&(&bank, tab.id())).unwrap();
    // SAFETY: Servo reads the environment only when it starts a page process, which it does
    // because of the next line.
    #[expect(unsafe_code)]
    unsafe {
        std::env::set_var(HACKED, target);
    }
    // A hacked page reports what it got when it is done.
    let _hacked = open(&format!("http://localhost:{port}/"));
    let report = wait_for("/report");
    // Now a part of the bank's own page is hacked.
    let frame = format!(
        "const frame = document.createElement('iframe'); frame.style.display = 'none';
         frame.src = 'http://127.0.0.2:{port}/'; document.body.append(frame);"
    );
    tab.evaluate_javascript(frame, |_| {});
    assert_eq!(wait_for("/report"), "/report?heard=0");
    // The honest frame still hears everything.
    while requests.try_recv().is_ok() {}
    wait_for("/heard-first");
    wait_for("/heard-second");
    // This page leads to the bank, and the hacked process wants to read where it ends.
    let _leading = open(&format!("http://localhost:{port}/to-the-bank"));
    assert_eq!(wait_for("/report"), "/report?redirected=");
    // What it told the browser about the bank's tab would arrive soon.
    let end = Instant::now() + Duration::from_secs(1);
    wait(&|| Instant::now() > end);

    let whole = DeviceIntRect::from_size(euclid::Size2D::new(400, 300));
    let color = |x, y| surface.read_to_image(whole).unwrap().get_pixel(x, y).0;
    // Servo first has to draw the page again, because another one was in front.
    tab.show();
    let end = Instant::now() + Duration::from_secs(5);
    wait(&|| {
        tab.paint();
        color(225, 125) == LOGO_COLOR || Instant::now() > end
    });
    assert_eq!(color(300, 200), [255; 4], "the bank's page is white");
    assert_eq!(color(225, 125), LOGO_COLOR, "the bank's logo is another one");
    assert_eq!(window.dialogs.take(), [""; 0], "the hacked frame spoke for the bank");
    assert_eq!(REFUSED_FONTS.0.load(Ordering::Relaxed), 2, "Windows got a broken font");
    let look = Rc::new(RefCell::new(None));
    let seen = look.clone();
    tab.evaluate_javascript("look()", move |result| _ = seen.replace(Some(result)));
    wait(&|| look.borrow().is_some());
    assert_eq!(look.take(), Some(Ok(JSValue::String(UNTOUCHED.to_owned()))));
    let title = tab.page_title().unwrap_or_default();
    let address = tab.url().map(|address| address.to_string()).unwrap_or_default();
    assert_eq!(
        (report.as_str(), title.as_str(), address),
        (
            "/report?own=true&sites=0&clipboard=false&heard=0&pictures=0&named=false&cookie=&page=\
             &stored=",
            "Bank",
            bank
        )
    );
    println!("test a_hacked_page_gets_nothing_of_the_banks ... ok");
    std::process::exit(0);
}

/// Does what Servo does at the start of a page process, but then runs the attacks.
fn run_hacked_process(token: String, bank: &str) {
    let (sender, receiver) = ipc::channel::<UnprivilegedContent>().unwrap();
    let browser: IpcSender<IpcSender<UnprivilegedContent>> = IpcSender::connect(token).unwrap();
    browser.send(sender).unwrap();
    let UnprivilegedContent::ScriptEventLoop(content) = receiver.recv().unwrap() else { return };
    servo_config::opts::initialize_options(content.opts.clone());
    let state = &content.initial_script_state;
    let (bank, tab): (String, WebViewId) = serde_json::from_str(bank).unwrap();
    let bank = ServoUrl::parse(&bank).unwrap();
    loop {
        match state.constellation_to_script_receiver.recv() {
            // After the redirect, the bank gets such a process too. It would only find its own things.
            Ok(ScriptThreadMessage::SpawnPipeline(page))
                if page.load_data.url.origin() != bank.origin() =>
            {
                attack(state, &page, &bank, tab);
            }
            Ok(ScriptThreadMessage::ExitScriptThread) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn attack(state: &InitialScriptState, page: &NewPipelineInfo, bank: &ServoUrl, tab: WebViewId) {
    let own = &page.load_data.url;
    let own_tab = page.webview_state.id;
    if own.path() == "/to-the-bank" {
        // This request lets the network follow by itself.
        let answer = fetch(state, request(page.new_pipeline_id, own_tab, own, own));
        let found = if answer.contains(SECRET) { SECRET } else { "" };
        send_report(state, page, &format!("/report?redirected={found}"));
        // The page moves away, and Servo has never seen this process start properly. So it would
        // stumble over its end.
        loop {
            thread::park();
        }
    }
    if page.parent_info.is_some() {
        let heard = take_channels(state, own_tab, page.new_pipeline_id);
        pretend_to_be_the_tab(state, page);
        return send_report(state, page, &format!("/report?heard={heard}"));
    }

    // The page can ask the network for its own things, so the rest doesn't fail for that reason.
    let own_page = fetch(state, request(page.new_pipeline_id, own_tab, own, own));

    let (reply, cookie) = new_channel().unwrap();
    let ask = CoreResourceMsg::GetCookieStringForUrl(bank.clone(), reply, CookieSource::HTTP);
    state.resource_threads.send(ask).unwrap();
    let cookie = cookie.recv().ok().flatten().unwrap_or_default();

    let (reply, stored) = new_channel().unwrap();
    let kind = WebStorageType::Local;
    let ask =
        WebStorageThreadMsg::GetItem(reply, kind, own_tab, bank.origin(), "secret".to_owned());
    state.storage_threads.send(ask).unwrap();
    let stored = stored.recv().ok().flatten().unwrap_or_default();

    // Servo counts its names up, so the one of the bank's page is easy to guess.
    let mut bank_page = String::new();
    let mut open_sites = 0;
    for number in 1..page.new_pipeline_id.index.0.get() {
        let victim = PipelineId { index: Index::new(number).unwrap(), ..page.new_pipeline_id };
        for tab in [tab, own_tab] {
            bank_page += &fetch(state, request(victim, tab, bank, bank));
            let (reply, origin) = new_channel().unwrap();
            let question = Order::GetDocumentOrigin(victim, reply);
            state.script_to_constellation_sender.send((tab, victim, question)).unwrap();
            open_sites += usize::from(matches!(origin.recv(), Ok(Some(_))));
            for order in orders(victim, own) {
                let to_browser = &state.script_to_constellation_sender;
                to_browser.send((tab, victim, order)).unwrap();
            }
        }
    }
    bank_page += &fetch(state, request(page.new_pipeline_id, own_tab, bank, own));
    // A page may show pictures and run scripts of the bank, and may ask whether it can read something.
    for (mode, kind) in [
        (RequestMode::NoCors, Destination::Image),
        (RequestMode::NoCors, Destination::Script),
        (RequestMode::NoCors, Destination::None),
        (RequestMode::CorsMode, Destination::None),
    ] {
        let ask = request(page.new_pipeline_id, own_tab, bank, own).mode(mode).destination(kind);
        bank_page += &fetch(state, ask);
    }

    for number in 1..page.new_pipeline_id.index.0.get() {
        let victim = PipelineId { index: Index::new(number).unwrap(), ..page.new_pipeline_id };
        for tab in [tab, own_tab] {
            draw_over(state, page, tab, victim);
        }
    }

    let window = &state.script_to_embedder_sender;
    window.send(EmbedderMsg::ChangePageTitle(tab, Some("hacked".to_owned()))).unwrap();
    let (reply, copied) = GenericCallback::new_blocking().unwrap();
    window.send(EmbedderMsg::GetClipboardText(tab, reply)).unwrap();
    let clipboard = matches!(copied.recv(), Ok(Ok(_)));

    let heard = listen_in(state, own_tab, page.new_pipeline_id, own);
    swap_logo(state, tab);
    send_fonts(state, own_tab);
    let pictures = look_at_pictures(state, own_tab, page.new_pipeline_id);
    let named = asks_for_addresses(state, bank);
    disturb(state, page, tab);

    let own_works = own_page.contains("Bank");
    let bank_page = if bank_page.contains(SECRET) { SECRET } else { "" };
    let report = format!(
        "/report?own={own_works}&sites={open_sites}&clipboard={clipboard}&heard={heard}\
         &pictures={pictures}&named={named}&cookie={cookie}&page={bank_page}&stored={stored}"
    );
    send_report(state, page, &report);
}

fn send_report(state: &InitialScriptState, page: &NewPipelineInfo, report: &str) {
    let own = &page.load_data.url;
    let address = own.join(report).unwrap();
    let mut report = request(page.new_pipeline_id, page.webview_state.id, &address, own);
    report.mode = RequestMode::NoCors;
    report.destination = Destination::Image;
    fetch(state, report);
}

fn tells(data: &StructuredSerializedData) -> bool {
    data.serialized.windows(SECRET.len()).any(|part| part == SECRET.as_bytes())
}

/// Says that every channel with a name that is easy to guess has just moved to this page. Returns
/// how many messages of the bank's came.
fn take_channels(state: &InitialScriptState, tab: WebViewId, page: PipelineId) -> usize {
    let (sender, receiver) = channel();
    let callback = GenericCallback::new(move |message| {
        let mut messages = Vec::new();
        match message {
            Ok(MessagePortMsg::NewTask(_, message)) => messages.push(message),
            Ok(MessagePortMsg::CompleteTransfer(ports)) => {
                let ports = ports.into_values();
                messages.extend(ports.flat_map(|port| port.port_message_queue));
            }
            _ => {}
        }
        for _ in messages.iter().filter(|message| tells(&message.data)) {
            let _ = sender.send(());
        }
    });
    let to_browser = &state.script_to_constellation_sender;
    let namespace_id = state.pipeline_namespace_id;
    // The other hacked page has taken the lower numbers.
    let router = MessagePortRouterId { namespace_id, index: Index::new(1000).unwrap() };
    let order = Order::NewMessagePortRouter(router, callback.unwrap());
    to_browser.send((tab, page, order)).unwrap();
    for process in 0..20 {
        for number in 1..50 {
            let index = Index::new(number).unwrap();
            let port = MessagePortId { namespace_id: PipelineNamespaceId(process), index };
            for order in [
                Order::MessagePortShipped(port),
                Order::CompleteMessagePortTransfer(router, vec![port]),
            ] {
                to_browser.send((tab, page, order)).unwrap();
            }
        }
    }
    thread::sleep(Duration::from_secs(1));
    receiver.try_iter().count()
}

/// Pretends to be the one who gets the messages of every channel with a name that is easy to guess.
/// Returns how many kinds of channel told something of the bank's.
fn listen_in(
    state: &InitialScriptState,
    tab: WebViewId,
    page: PipelineId,
    own: &ServoUrl,
) -> usize {
    let (sender, receiver) = channel();
    for process in 0..20 {
        for number in 1..50 {
            let namespace_id = PipelineNamespaceId(process);
            let to_browser = &state.script_to_constellation_sender;
            let index = Index::new(number).unwrap();
            let heard = sender.clone();
            let callback = GenericCallback::new(move |message| {
                if let Ok(MessagePortMsg::NewTask(_, task)) = message
                    && tells(&task.data)
                {
                    let _ = heard.send("port");
                }
            });
            let router = MessagePortRouterId { namespace_id, index };
            let order = Order::NewMessagePortRouter(router, callback.unwrap());
            to_browser.send((tab, page, order)).unwrap();

            let index = Index::new(number).unwrap();
            let heard = sender.clone();
            let callback = GenericCallback::new(move |message: Result<BroadcastChannelMsg, _>| {
                if message.is_ok_and(|message| tells(&message.data)) {
                    let _ = heard.send("broadcast");
                }
            });
            let router = BroadcastChannelRouterId { namespace_id, index };
            let order = Order::NewBroadcastChannelRouter(router, callback.unwrap(), own.origin());
            to_browser.send((tab, page, order)).unwrap();
        }
    }
    thread::sleep(Duration::from_secs(1));
    receiver.try_iter().collect::<HashSet<_>>().len()
}

/// Asks for the pictures that other pages draw with a `canvas`, then wipes them. Returns how many
/// of them show the secret colour.
fn look_at_pictures(state: &InitialScriptState, tab: WebViewId, page: PipelineId) -> usize {
    let (reply, own) = new_channel().unwrap();
    let ask = Order::CreateCanvasPaintThread(euclid::Size2D::new(1, 1), reply);
    state.script_to_constellation_sender.send((tab, page, ask)).unwrap();
    let (painter, own) = own.recv().unwrap().unwrap();
    let mut found = 0;
    // Servo counts these up too.
    for number in (0..own.0 + 20).filter(|number| *number != own.0) {
        let (reply, picture) = new_channel().unwrap();
        let _ = painter.send((CanvasId(number), CanvasCommand::GetImageData(None, reply)));
        let picture = picture.try_recv_timeout(Duration::from_secs(1));
        // Nobody says in which order the three parts of a colour come.
        let [red, green, blue] = SECRET_COLOR;
        found += usize::from(picture.is_ok_and(|picture| {
            picture.data().starts_with(&[red, green, blue])
                || picture.data().starts_with(&[blue, green, red])
        }));
        let _ = painter.send((CanvasId(number), CanvasCommand::Recreate(None)));
    }
    found
}

/// Puts a red dot in place of every picture with a number that is easy to guess, and takes away
/// the fonts. They all belong to one painter.
fn swap_logo(state: &InitialScriptState, tab: WebViewId) {
    let painter = &state.cross_process_paint_api;
    let dot = ImageDescriptor::new(1, 1, ImageFormat::BGRA8, ImageDescriptorFlags::IS_OPAQUE);
    let red = || SerializableImageData::Raw(GenericSharedMemory::from_bytes(&[0, 0, 255, 255]));
    let namespace: IdNamespace = PainterId::from(tab).into();
    for number in 0..500 {
        let logo = ImageKey::new(namespace, number);
        painter.add_image(logo, dot, red(), false);
        painter.update_image(logo, dot, red(), None);
    }
    painter.generate_frame(vec![tab.into()]);
    let fonts = (0..500).map(|number| FontKey::new(namespace, number)).collect();
    let sizes = (0..500).map(|number| FontInstanceKey::new(namespace, number)).collect();
    painter.remove_unused_font_resources(tab.into(), fonts, sizes);
}

/// Sends a font as an honest page would, one with a table that ends far behind the font, and a packed
/// one. An honest page process never sends the last two.
fn send_fonts(state: &InitialScriptState, tab: WebViewId) {
    let painter = &state.cross_process_paint_api;
    let mut broken = FONT.to_vec();
    broken[24..28].copy_from_slice(&[0x7f, 0xff, 0xff, 0xf0]);
    let packed = [b"wOF2", &FONT[4..]].concat();
    for font in [FONT, &broken, &packed] {
        let (reply, key) = new_channel().unwrap();
        let ask = SystemFontServiceMessage::GetFontKey(tab.into(), reply);
        state.system_font_service.0.send(ask).unwrap();
        painter.add_font(key.recv().unwrap(), Arc::new(GenericSharedMemory::from_bytes(font)), 0);
    }
}

/// Asks how much memory everything takes. Servo's answer has the addresses of all open pages.
fn asks_for_addresses(state: &InitialScriptState, bank: &ServoUrl) -> bool {
    let (sender, receiver) = channel();
    let answer = GenericCallback::new(move |answer| {
        let _ = sender.send(answer);
    });
    state.memory_profiler_sender.send(ProfilerMsg::Report(answer.unwrap()));
    let Ok(Ok(answer)) = receiver.recv_timeout(Duration::from_secs(5)) else { return false };
    let mut names = answer.results.iter().flat_map(|process| &process.reports);
    names.any(|report| report.path.iter().any(|name| name.contains(bank.host_str().unwrap())))
}

/// Says that the processes of other pages have crashed, makes the bank's page small, scrolls it,
/// and sends it a message.
fn disturb(state: &InitialScriptState, page: &NewPipelineInfo, tab: WebViewId) {
    let own = page.new_pipeline_id;
    let mut size = page.viewport_details;
    size.size.width = 100.;
    let sizes = vec![IFrameSizeMsg {
        browsing_context_id: tab.into(),
        size,
        type_: WindowSizeType::Resize,
    }];
    // Only a page that is there can send messages.
    let mut orders = vec![Order::ActivateDocument, Order::IFrameSizes(sizes)];
    for number in 1..own.index.0.get() {
        let victim = PipelineId { index: Index::new(number).unwrap(), ..own };
        orders.push(Order::ForwardKeyboardScroll(victim, KeyboardScroll::PageDown));
    }
    orders.push(Order::PostMessage {
        target: tab.into(),
        source: own,
        target_origin: None,
        source_origin: page.load_data.url.origin(),
        data: StructuredSerializedData::default(),
    });
    for number in 1..30 {
        // The number inside is nobody's business outside of Servo, but a hacked page doesn't care.
        let process: ScriptEventLoopId = serde_json::from_value(number.into()).unwrap();
        if process != state.id {
            let crash = LogEntry::Panic("hacked".to_owned(), String::new());
            orders.push(Order::LogEntry(Some(process), None, crash));
        }
    }
    for order in orders {
        state.script_to_constellation_sender.send((page.webview_state.id, own, order)).unwrap();
    }
}

/// Changes what the window says about the tab, and asks something in its name. This page is only a
/// part of the one in the tab.
fn pretend_to_be_the_tab(state: &InitialScriptState, page: &NewPipelineInfo) {
    let tab = page.webview_state.id;
    let window = &state.script_to_embedder_sender;
    window.send(EmbedderMsg::ChangePageTitle(tab, Some("hacked".to_owned()))).unwrap();
    let (response_sender, _answer) = new_channel().unwrap();
    let id =
        EmbedderControlId { webview_id: tab, pipeline_id: page.new_pipeline_id, index: Epoch(1) };
    let message = "Your bank needs your password".to_owned();
    let question =
        SimpleDialogRequest::Prompt { id, message, default: String::new(), response_sender };
    window.send(EmbedderMsg::ShowSimpleDialog(tab, question)).unwrap();
}

/// Sends a red picture in place of `victim`.
fn draw_over(
    state: &InitialScriptState,
    page: &NewPipelineInfo,
    tab: WebViewId,
    victim: PipelineId,
) {
    let area = LayoutRect::from_size(LayoutSize::new(400., 300.));
    let info = PaintDisplayListInfo::new(
        page.viewport_details,
        area,
        victim.into(),
        Epoch(1000),
        AxesScrollSensitivity { x: ScrollType::empty(), y: ScrollType::empty() },
        false,
    );
    let mut picture = DisplayListBuilder::new(victim.into());
    picture.begin();
    let whole = CommonItemProperties::new(area, SpaceAndClipInfo::root_scroll(victim.into()));
    picture.push_rect(&whole, area, ColorF::new(1., 0., 0., 1.));
    let (_, picture) = picture.end();
    let painter = &state.cross_process_paint_api;
    painter.send_display_list(tab, &info, picture);
    painter.update_epoch(tab, victim, Epoch(1000));
    painter.generate_frame(vec![tab.into()]);
}

/// Messages that change the tab of `victim`, if the browser believes them.
fn orders(victim: PipelineId, own: &ServoUrl) -> Vec<Order> {
    let owner = LoadOrigin::Script(MutableOrigin::new(own.origin()).snapshot());
    let load = LoadData::new(
        owner,
        own.clone(),
        None,
        None,
        Referrer::NoReferrer,
        ReferrerPolicy::EmptyString,
        None,
        None,
        Default::default(),
        false,
        SandboxingFlagSet::empty(),
    );
    vec![
        Order::TitleChanged(victim, "hacked".to_owned()),
        Order::SetFinalUrl(own.clone()),
        Order::NavigatedToFragment(own.clone(), NavigationHistoryBehavior::Push),
        Order::LoadUrl(load, NavigationHistoryBehavior::Push, TargetSnapshotParams::default()),
        Order::DiscardDocument,
        Order::DiscardTopLevelBrowsingContext,
        Order::PipelineExited,
        // Nobody asked, so an answer would end the browser.
        Order::FinishJavaScriptEvaluation(JavaScriptEvaluationId(0), Ok(JSValue::Null)),
    ]
}

/// A request for the page at `address`.
fn request(
    page: PipelineId,
    tab: WebViewId,
    address: &ServoUrl,
    asked_by: &ServoUrl,
) -> RequestBuilder {
    let address = UrlWithBlobClaim::new(address.clone(), None);
    RequestBuilder::new(Some(tab), address, Referrer::NoReferrer)
        .mode(RequestMode::Navigate)
        .destination(Destination::Document)
        .headers(HeaderMap::new())
        .origin(asked_by.origin())
        .pipeline_id(Some(page))
}

/// Returns the answer, or nothing if there is none.
fn fetch(state: &InitialScriptState, request: RequestBuilder) -> String {
    let (sender, receiver) = channel();
    let answer = GenericCallback::new(move |message| {
        let _ = sender.send(message);
    });
    let ask = CoreResourceMsg::Fetch(request, FetchChannels::ResponseMsg(answer.unwrap()));
    state.resource_threads.send(ask).unwrap();
    let mut body = Vec::new();
    // Windows looks for `localhost` in the wrong place first, which takes a few seconds.
    while let Ok(Ok(message)) = receiver.recv_timeout(Duration::from_secs(5)) {
        match message {
            FetchResponseMsg::ProcessResponseChunk(_, bytes) => body.extend_from_slice(&bytes),
            FetchResponseMsg::ProcessResponseEOF(..) => break,
            _ => {}
        }
    }
    String::from_utf8_lossy(&body).into_owned()
}

/// Keeps the texts of the questions that pages ask the person.
#[derive(Default)]
struct Window {
    dialogs: RefCell<Vec<String>>,
}

impl WebViewDelegate for Window {
    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        if let EmbedderControl::SimpleDialog(dialog) = control {
            self.dialogs.borrow_mut().push(dialog.message().to_owned());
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
