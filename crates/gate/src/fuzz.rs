//! For the machine that sends broken messages, see `fuzz/README.md`. It isn't part of the browser.
//!
//! The messages take the same way as the ones of a hacked page process: raw bytes and a few channels
//! go into a pipe that Servo reads from. Whatever the gate lets through has to keep its rules.

use std::cell::OnceCell;
use std::sync::Once;

use ipc_channel::TryRecvError;
use ipc_channel::ipc::{IpcReceiver, IpcSender, OpaqueIpcSender, channel};
use net_traits::filemanager_thread::FileManagerThreadMsg;
use net_traits::request::{Destination, Origin, RedirectMode, RequestMode};
use net_traits::{CookieSource, CoreResourceMsg, FetchChannels, FetchResponseMsg};
use serde::ser::{Serialize, SerializeTuple, Serializer};
use servo_base::generic_channel::{self, GenericCallback, GenericSender};
use servo_base::id::{TEST_PIPELINE_ID, TEST_WEBVIEW_ID};
use servo_config::opts::{Opts, initialize_options};
use servo_url::ImmutableOrigin;
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};

use crate::gate::{Gate, Load, Way};
use crate::site;
use crate::test_requests::{origin, request, site as in_tab, url};

const NEWS: &str = "https://www.news.example/";
const WIDGET: &str = "https://widget.example/";

/// What a hacked page process can put into a pipe. Nobody ever reads it as this.
struct Raw<'a> {
    bytes: &'a [u8],
    channels: [IpcSender<()>; 2],
}

impl Serialize for Raw<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Neither a tuple nor a byte in it gets anything around it.
        let mut raw = serializer.serialize_tuple(self.bytes.len() + self.channels.len())?;
        for byte in self.bytes {
            raw.serialize_element(byte)?;
        }
        for channel in &self.channels {
            raw.serialize_element(channel)?;
        }
        raw.end()
    }
}

// The pipe wants to know this, but the other end reads something else.
impl<'de> serde::Deserialize<'de> for Raw<'_> {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(serde::de::Error::custom("nobody reads this"))
    }
}

/// Without this, Servo would believe that everything runs in one process.
fn use_many_processes() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| initialize_options(Opts { multiprocess: true, ..Opts::default() }));
}

/// A pipe that reads messages of the type `T`.
struct Pipe<T> {
    into: OpaqueIpcSender,
    out: IpcReceiver<T>,
    channel: IpcSender<()>,
    answers: IpcReceiver<()>,
}

impl<T: for<'de> serde::Deserialize<'de> + Serialize> Pipe<T> {
    fn new() -> Self {
        use_many_processes();
        let (into, out) = channel::<T>().expect("a pipe");
        let (channel, answers) = channel().expect("a pipe");
        Self { into: into.to_opaque(), out, channel, answers }
    }

    fn take(&self, bytes: &[u8]) -> Option<T> {
        // A full pipe would stop the gate when it answers.
        while !matches!(self.answers.try_recv(), Err(TryRecvError::Empty)) {}
        let channels = [self.channel.clone(), self.channel.clone()];
        self.into.clone().to::<Raw>().send(Raw { bytes, channels }).expect("room in the pipe");
        self.out.recv().ok()
    }
}

/// The gates of three page processes: with the page in the tab, with a frame in it, and with a clean
/// page. The first byte chooses one.
fn gate(bytes: &[u8]) -> Option<(Gate, &'static str, &[u8])> {
    let (choice, bytes) = bytes.split_first()?;
    let news = || Gate::new(&url(NEWS), None, None, |_| {});
    let (gate, own) = match choice % 3 {
        0 => (news(), NEWS),
        1 => (Gate::new(&url(WIDGET), Some(news().tab()), None, |_| {}), WIDGET),
        _ => (Gate::new(&url(NEWS), None, Some(1), |_| {}), NEWS),
    };
    gate.add_tab(TEST_WEBVIEW_ID);
    let load = Load {
        address: url(own),
        in_tab: own == NEWS,
        asked_by_person: false,
        is_sandboxed: false,
        way: Way::default(),
    };
    gate.open(TEST_PIPELINE_ID, load);
    Some((gate, own, bytes))
}

/// Sends a message to the network.
pub fn network(bytes: &[u8]) {
    thread_local!(static PIPE: OnceCell<Pipe<CoreResourceMsg>> = const { OnceCell::new() });
    let Some((gate, own, bytes)) = gate(bytes) else { return };
    let message = PIPE.with(|pipe| pipe.get_or_init(Pipe::new).take(bytes));
    let Some(message) = message.and_then(|message| gate.check_network(message)) else { return };
    let owns =
        |origin: &ImmutableOrigin| !origin.is_tuple() || site(origin) == site(&url(own).origin());
    match message {
        CoreResourceMsg::Fetch(request, _) => {
            assert!(request.target_webview_id.is_none_or(|tab| tab == TEST_WEBVIEW_ID));
            let client = request.client.expect("the gate writes one");
            let inside = Some(in_tab(NEWS));
            if request.mode == RequestMode::Navigate {
                assert_eq!(request.url.url(), url(own));
                assert_eq!(request.redirect_mode, RedirectMode::Manual);
                assert_eq!(request.destination == Destination::Document, own == NEWS);
                assert!(own == NEWS || client.network_partition_key == inside);
            } else {
                assert_eq!(client.network_partition_key, inside);
                assert_ne!(request.destination, Destination::Document);
                for origin in [request.origin, client.origin] {
                    assert!(!matches!(origin, Origin::Origin(origin) if !owns(&origin)));
                }
            }
        }
        CoreResourceMsg::FetchRedirect(request, ..) => {
            assert_eq!(request.redirect_mode, RedirectMode::Manual);
        }
        CoreResourceMsg::GetCookieStringForUrl(address, _, source)
        | CoreResourceMsg::SetCookiesForUrl(address, _, source) => {
            assert!(own == NEWS && owns(&address.origin()) && address.origin().is_tuple());
            assert!(matches!(source, CookieSource::NonHTTP));
        }
        CoreResourceMsg::ToFileManager(FileManagerThreadMsg::SelectFiles(id, request, _)) => {
            assert_eq!(id.webview_id, TEST_WEBVIEW_ID);
            assert!(owns(&request.origin) && request.current_paths.is_empty());
            assert!(!request.accept_current_paths_for_testing);
        }
        CoreResourceMsg::ToFileManager(FileManagerThreadMsg::ReadFile(_, _, origin)) => {
            assert!(owns(&origin));
        }
        CoreResourceMsg::ToFileManager(_)
        | CoreResourceMsg::SetHistoryState(..)
        | CoreResourceMsg::GetHistoryState(..)
        | CoreResourceMsg::RemoveHistoryStates(_)
        | CoreResourceMsg::Cancel(_)
        | CoreResourceMsg::TotalSizeOfInFlightKeepAliveRecords(..) => {}
        other => panic!("a page may not ask for this: {other:?}"),
    }
}

/// Sends a message to the storage.
pub fn storage(bytes: &[u8]) {
    use WebStorageThreadMsg::*;
    thread_local!(static PIPE: OnceCell<Pipe<WebStorageThreadMsg>> = const { OnceCell::new() });
    let Some((gate, own, bytes)) = gate(bytes) else { return };
    let message = PIPE.with(|pipe| pipe.get_or_init(Pipe::new).take(bytes));
    let Some(message) = message.and_then(|message| gate.check_storage(message)) else { return };
    match message {
        Length(_, _, _, origin)
        | Key(_, _, _, origin, _)
        | Keys(_, _, _, origin)
        | GetItem(_, _, _, origin, _)
        | SetItem(_, _, _, origin, _, _)
        | RemoveItem(_, _, _, origin, _)
        | Clear(_, _, _, origin) => {
            if let ImmutableOrigin::Tuple(scheme, host, _) = &origin {
                let host = host.to_string();
                let is_news = |host: &str| format!(".{host}").ends_with(".news.example");
                let is_its_own = own == NEWS
                    && (is_news(&host) || host.strip_suffix(".clean1").is_some_and(is_news));
                // No website has a plus in front of its address, or one of these endings.
                let is_marked = scheme.contains('+')
                    || [".clean1-inside", ".clean1-claimed"].iter().any(|end| host.ends_with(end));
                assert!(is_its_own || is_marked, "{origin:?}");
            }
        }
        Clone { .. } => {}
        other => panic!("a page may not ask for this: {other:?}"),
    }
}

fn answers<T: Serialize + for<'de> serde::Deserialize<'de>>() -> GenericSender<T> {
    generic_channel::channel().expect("a pipe").0
}

fn nobody() -> GenericCallback<FetchResponseMsg> {
    GenericCallback::new(|_| ()).expect("a pipe")
}

/// Writes a few good messages into the folder that the machine begins with. It breaks them in more and
/// more places.
pub fn write_first(program: &str) {
    let Some(folder) = std::env::var_os("HEDGEWREN_START") else { return };
    for (_, name, bytes) in first().into_iter().filter(|(goes_to, ..)| *goes_to == program) {
        std::fs::write(std::path::Path::new(&folder).join(name), bytes).expect("room for it");
    }
}

fn first() -> Vec<(&'static str, String, Vec<u8>)> {
    let mut seeds = Vec::new();
    use_many_processes();
    for (choice, own) in [NEWS, WIDGET].into_iter().enumerate() {
        let page = request(own, Destination::Document, own);
        let page = page.mode(RequestMode::Navigate).pipeline_id(Some(TEST_PIPELINE_ID));
        let picture = request("https://cdn.example/a.png", Destination::Image, own);
        let messages = [
            CoreResourceMsg::Fetch(page, FetchChannels::ResponseMsg(nobody())),
            CoreResourceMsg::Fetch(picture.clone(), FetchChannels::ResponseMsg(nobody())),
            CoreResourceMsg::Fetch(picture, FetchChannels::Prefetch),
            CoreResourceMsg::GetCookieStringForUrl(url(own), answers(), CookieSource::HTTP),
            CoreResourceMsg::Cancel(Vec::new()),
        ];
        for message in messages {
            let bytes = postcard::to_stdvec(&message).expect("a good message");
            seeds.push((
                "network",
                format!("first-{}", seeds.len()),
                [vec![choice as u8], bytes].concat(),
            ));
        }
        let kind = WebStorageType::Local;
        let (tab, origin) = (TEST_WEBVIEW_ID, origin(own));
        let text = "a".to_owned();
        let messages = [
            WebStorageThreadMsg::GetItem(answers(), kind, tab, origin.clone(), text.clone()),
            WebStorageThreadMsg::SetItem(answers(), kind, tab, origin, text.clone(), text),
        ];
        for message in messages {
            let bytes = postcard::to_stdvec(&message).expect("a good message");
            seeds.push((
                "storage",
                format!("first-{}", seeds.len()),
                [vec![choice as u8], bytes].concat(),
            ));
        }
    }
    seeds
}
