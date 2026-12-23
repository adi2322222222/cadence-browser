//! Opens a bank in one tab and a hacked page in another.
//!
//! The process of the hacked page doesn't run Servo. It has the same connections to the browser
//! and sends whatever could bring it something of the bank's.

#[path = "../src/settings.rs"]
#[allow(dead_code, unused_imports)]
mod settings;

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::mpsc::{SyncSender, channel, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use cadence_core::Url;
use content_security_policy::sandboxing_directive::SandboxingFlagSet;
use embedder_traits::{EmbedderMsg, JSValue, JavaScriptEvaluationId};
use http::HeaderMap;
use ipc_channel::ipc::{self, IpcSender};
use net_traits::blob_url_store::UrlWithBlobClaim;
use net_traits::request::{Destination, Referrer, RequestBuilder, RequestMode};
use net_traits::{CookieSource, CoreResourceMsg, FetchChannels, FetchResponseMsg, ReferrerPolicy};
use paint_api::display_list::{AxesScrollSensitivity, PaintDisplayListInfo, ScrollType};
use script_traits::{InitialScriptState, NewPipelineInfo, ScriptThreadMessage};
use servo::{
    DeviceIntPoint, DeviceIntRect, EventLoopWaker, RenderingContext, ServoBuilder,
    SoftwareRenderingContext, WebView, WebViewBuilder,
};
use servo_base::Epoch;
use servo_base::generic_channel::{GenericCallback, GenericSend, channel as new_channel};
use servo_base::id::{
    BroadcastChannelRouterId, Index, MessagePortRouterId, PipelineId, PipelineNamespaceId,
    WebViewId,
};
use servo_constellation::UnprivilegedContent;
use servo_constellation_traits::{
    BroadcastChannelMsg, LoadData, LoadOrigin, MessagePortMsg, NavigationHistoryBehavior,
    ScriptToConstellationMessage as Order, StructuredSerializedData, TargetSnapshotParams,
};
use servo_url::{MutableOrigin, ServoUrl};
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};
use webrender_api::units::{LayoutRect, LayoutSize};
use webrender_api::{ColorF, CommonItemProperties, DisplayListBuilder, SpaceAndClipInfo};
use winit::dpi::PhysicalSize;

const TIME_LIMIT: Duration = Duration::from_secs(50);
/// Tells a page process that it is the hacked one, and Servo's name for the bank's tab. On Windows
/// this is one of the few variables that reach a page process.
const HACKED: &str = "CADENCE_REPORT_PROCESSES";
const SECRET: &str = "secret-of-the-bank";

/// The bank's page talks to a hidden frame with another page of the bank, and to one with a page of
/// another website, which has a process of its own.
const CHANNELS: &str = "
    const everyone = new BroadcastChannel('bank');
    const tell = channel => setInterval(() => channel.postMessage(localStorage.secret), 50);
    if (parent !== window) {
        onmessage = event => event.ports[0].onmessage = () => {};
        tell(everyone);
    } else for (const host of ['127.0.0.1', 'localhost']) {
        const { port1, port2 } = new MessageChannel();
        const frame = document.createElement('iframe');
        frame.style.display = 'none';
        frame.src = `http://${host}:${location.port}/frame`;
        frame.onload = () => {
            frame.contentWindow.postMessage('', '*', [port2]);
            tell(port1);
        };
        document.body.append(frame);
    }";

fn main() {
    let Some(token) = cadence_engine::page_process_token(std::env::args()) else {
        return run_browser();
    };
    cadence_sandbox::enter_page_process(|| match std::env::var(HACKED) {
        Ok(bank) => run_hacked_process(token, &bank),
        Err(_) => cadence_engine::run_page_process(token),
    })
}

fn run_browser() {
    // The hacked process ignores the request to end, so never wait for it.
    let show = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        show(panic);
        std::process::exit(1);
    }));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, requests) = channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            let body = format!(
                "<title>Bank</title>{SECRET}<script>
                 localStorage.secret = '{SECRET}'; document.cookie = 'secret={SECRET}';
                 {CHANNELS}</script>"
            );
            let length = body.len();
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
            let _ = stream.write_all(answer.as_bytes());
            let _ = sender.send(request.join("\n"));
        }
    });
    let bank = format!("http://127.0.0.1:{port}/");

    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (sender, wakeups) = sync_channel(1);
    let servo = ServoBuilder::default()
        .opts(settings::options())
        .preferences(settings::preferences())
        .event_loop_waker(Box::new(Waker(sender)))
        .build();
    let surface: Rc<dyn RenderingContext> =
        Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(400, 300)).unwrap());
    let open = |address: &str| -> WebView {
        let address = Url::parse(address).unwrap();
        WebViewBuilder::new(&servo, surface.clone()).url(address).build()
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
    // The frames need honest processes too.
    let frames = std::cell::Cell::new(0);
    wait(&|| {
        let new = requests.try_iter().filter(|request| request.starts_with("GET /frame"));
        frames.set(frames.get() + new.count());
        frames.get() == 2
    });

    let target = serde_json::to_string(&(&bank, tab.id())).unwrap();
    // SAFETY: Servo reads the environment only when it starts a page process, which it does
    // because of the next line.
    #[expect(unsafe_code)]
    unsafe {
        std::env::set_var(HACKED, target);
    }
    let _hacked = open(&format!("http://localhost:{port}/"));
    // The hacked page reports what it got when it is done.
    let report = std::cell::RefCell::new(String::new());
    wait(&|| {
        while let Ok(request) = requests.try_recv() {
            let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
            if path.starts_with("/report") {
                *report.borrow_mut() = path;
            }
        }
        !report.borrow().is_empty()
    });
    // What it told the browser about the bank's tab would arrive soon.
    let end = Instant::now() + Duration::from_secs(1);
    wait(&|| Instant::now() > end);

    tab.show();
    tab.paint();
    let corner = DeviceIntRect::from_origin_and_size(
        DeviceIntPoint::new(300, 200),
        euclid::Size2D::new(1, 1),
    );
    let color = surface.read_to_image(corner).unwrap().get_pixel(0, 0).0;
    assert_eq!(color, [255; 4], "the bank's page is white");
    let title = tab.page_title().unwrap_or_default();
    let address = tab.url().map(|address| address.to_string()).unwrap_or_default();
    assert_eq!(
        (report.borrow().as_str(), title.as_str(), address),
        ("/report?own=true&sites=0&clipboard=false&heard=0&cookie=&page=&stored=", "Bank", bank)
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
            Ok(ScriptThreadMessage::SpawnPipeline(page)) => {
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

    let own_works = own_page.contains("Bank");
    let bank_page = if bank_page.contains(SECRET) { SECRET } else { "" };
    let report = format!(
        "/report?own={own_works}&sites={open_sites}&clipboard={clipboard}&heard={heard}&cookie={cookie}&page={bank_page}\
         &stored={stored}"
    );
    let mut report = request(page.new_pipeline_id, own_tab, &own.join(&report).unwrap(), own);
    report.mode = RequestMode::NoCors;
    report.destination = Destination::Image;
    fetch(state, report);
}

/// Pretends to be the one who gets the messages of every channel with a name that is easy to guess.
/// Returns how many kinds of channel told something of the bank's.
fn listen_in(
    state: &InitialScriptState,
    tab: WebViewId,
    page: PipelineId,
    own: &ServoUrl,
) -> usize {
    let tells = |data: &StructuredSerializedData| {
        data.serialized.windows(SECRET.len()).any(|part| part == SECRET.as_bytes())
    };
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
