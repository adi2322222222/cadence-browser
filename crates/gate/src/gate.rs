//! Stands between a page process and the network and storage.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use crossbeam_channel::{never, select};
use log::warn;
use net_traits::pub_domains::Site;
use net_traits::request::{
    Destination, InsecureRequestsPolicy, Origin, PreloadedResources, RequestBuilder, RequestClient,
};
use net_traits::{CoreResourceMsg, ResourceThreads};
use servo_base::generic_channel::{GenericReceiver, GenericSend, GenericSender, channel};
use servo_base::id::{PipelineId, WebViewId};
use servo_url::{Host, ImmutableOrigin, ServoUrl};
use storage_traits::StorageThreads;
use storage_traits::webstorage_thread::WebStorageThreadMsg;
use uuid::Uuid;

use crate::{host, site};

/// Decides what one page process may ask the network and the storage for.
#[derive(Clone)]
pub struct Gate(Arc<Mutex<Pages>>);

/// The pages in one page process.
struct Pages {
    /// The sites in the tabs that these pages are in, the latest one last. A process shows one
    /// site, so there are more only if a page moved on to another site while it was loading.
    tabs: Vec<Host>,
    /// Pages that open in a tab, and whether the person asked for them. If not, a website did.
    opening: HashMap<PipelineId, bool>,
    /// Servo's names for the tabs that these pages are in.
    tab_names: HashSet<WebViewId>,
    /// Stands for the site in the tab if that has none, as with a `data:` page.
    nameless: Host,
}

impl Gate {
    /// For a new page process. `tab` is the site in the tab, or `None` if this process will
    /// show the page in the tab itself.
    pub fn new(tab: Option<Host>) -> Self {
        Self(Arc::new(Mutex::new(Pages {
            tabs: Vec::from_iter(tab),
            opening: HashMap::new(),
            tab_names: HashSet::new(),
            nameless: Host::Domain(Uuid::new_v4().simple().to_string()),
        })))
    }

    /// Announces that a page in this process belongs to a tab. The browser shows what comes of
    /// a request in the tab that the request names, so a page may only name its own.
    pub fn add_tab(&self, name: WebViewId) {
        self.pages().tab_names.insert(name);
    }

    /// Announces a page that opens in a tab.
    pub fn open_in_tab(&self, page: PipelineId, asked_by_person: bool) {
        self.pages().opening.insert(page, asked_by_person);
    }

    /// The site in the tab that shows the page at `address`, which runs in this process.
    pub fn tab_around(&self, address: &ServoUrl) -> Host {
        self.pages().tab(site(&address.origin())).clone()
    }

    /// The origin to use for what a page stores. Every tab site gets its own one for a website
    /// that is part of it.
    pub fn storage_origin(&self, origin: ImmutableOrigin) -> ImmutableOrigin {
        self.pages().storage_origin(origin)
    }

    /// Returns the connections for the page process. They lead through this gate.
    pub fn connect(
        &self,
        network: ResourceThreads,
        storage: StorageThreads,
    ) -> (ResourceThreads, StorageThreads) {
        let (to_network, from_network) = new_channel();
        let (to_storage, from_storage) = new_channel();
        let gate = self.clone();
        let from_network = from_network.route_preserving_errors();
        let from_storage = from_storage.route_preserving_errors();
        // A thread for every page process, so that a slow one can't hold up the others.
        let watch = move || gate.watch(from_network, from_storage, &network, &storage);
        thread::Builder::new().name("Gate".into()).spawn(watch).expect("can start a thread");
        let storage = StorageThreads::new(nowhere(), nowhere(), to_storage, nowhere());
        (ResourceThreads::new(to_network), storage)
    }

    fn watch(
        &self,
        mut from_network: Routed<CoreResourceMsg>,
        mut from_storage: Routed<WebStorageThreadMsg>,
        network: &ResourceThreads,
        storage: &StorageThreads,
    ) {
        let mut open = 2;
        while open > 0 {
            select! {
                recv(from_network) -> message => match message {
                    Ok(Ok(message)) => if let Some(message) = self.check_network(message) {
                        let _ = network.send(message);
                    },
                    Ok(Err(error)) => warn!("A page sent something unreadable: {error}"),
                    Err(_) => (from_network, open) = (never(), open - 1),
                },
                recv(from_storage) -> message => match message {
                    Ok(Ok(message)) => if let Some(message) = self.check_storage(message) {
                        let _ = storage.send(message);
                    },
                    Ok(Err(error)) => warn!("A page sent something unreadable: {error}"),
                    Err(_) => (from_storage, open) = (never(), open - 1),
                },
            }
        }
    }

    /// Returns what may go on to the network, or `None` if nothing may.
    fn check_network(&self, mut message: CoreResourceMsg) -> Option<CoreResourceMsg> {
        use CoreResourceMsg::*;
        let allowed = match &mut message {
            Fetch(request, _) => {
                let address = request.url.url();
                self.pages().note_tab(request, &address)
            }
            FetchRedirect(request, answer, _) => match &answer.location_url {
                Some(Ok(address)) => self.pages().note_tab(request, address),
                _ => false,
            },
            // Scripts read and write the cookies of their own page this way.
            GetCookieStringForUrl(address, reply, _) => {
                let allowed = self.pages().is_in_tab(address);
                if !allowed {
                    let _ = reply.send(None);
                }
                // The page got its answer, so there is nothing to warn about.
                return allowed.then_some(message);
            }
            SetCookiesForUrl(address, ..) => {
                return self.pages().is_in_tab(address).then_some(message);
            }
            Cancel(_)
            | GetHistoryState(..)
            | SetHistoryState(..)
            | RemoveHistoryStates(_)
            | ToFileManager(_)
            | TotalSizeOfInFlightKeepAliveRecords(..) => true,
            // The rest is for the browser itself or belongs to features that are off.
            _ => false,
        };
        if !allowed {
            warn!("Refused what a page asked the network for");
        }
        allowed.then_some(message)
    }

    /// Returns what may go on to the storage, or `None` if nothing may.
    fn check_storage(&self, mut message: WebStorageThreadMsg) -> Option<WebStorageThreadMsg> {
        use WebStorageThreadMsg::*;
        match &mut message {
            Length(_, _, _, origin)
            | Key(_, _, _, origin, _)
            | Keys(_, _, _, origin)
            | GetItem(_, _, _, origin, _)
            | SetItem(_, _, _, origin, _, _)
            | RemoveItem(_, _, _, origin, _)
            | Clear(_, _, _, origin) => *origin = self.storage_origin(origin.clone()),
            Clone { .. } => {}
            // The rest is for the browser itself.
            ListOrigins(..) | ClearDataForSites(..) | Exit(_) | CollectMemoryReport(_) => {
                warn!("Refused what a page asked the storage for");
                return None;
            }
        }
        Some(message)
    }

    fn pages(&self) -> MutexGuard<'_, Pages> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Pages {
    /// The site in the tab for a page of `site`.
    fn tab(&self, site: Option<Host>) -> &Host {
        let own = self.tabs.iter().find(|&tab| Some(tab) == site.as_ref());
        own.or(self.tabs.last()).unwrap_or(&self.nameless)
    }

    fn is_in_tab(&self, address: &ServoUrl) -> bool {
        site(&address.origin()).is_some_and(|site| self.tabs.contains(&site))
    }

    /// Writes on the request what [`Cookies::of`](crate::Cookies::of) and the network cache need
    /// to know. Returns whether the request makes sense.
    ///
    /// For a page in a tab, that is the site that asked for it, or nothing if the person did. For
    /// anything else, it is the site in the tab.
    fn note_tab(&mut self, request: &mut RequestBuilder, address: &ServoUrl) -> bool {
        if request.target_webview_id.is_some_and(|tab| !self.tab_names.contains(&tab)) {
            return false;
        }
        // Servo leaves out the client for a few requests, such as the one for `/favicon.ico`.
        if request.client.is_none() && matches!(request.origin, Origin::Client) {
            return false;
        }
        let client = request.client.get_or_insert_with(|| client(request.origin.clone()));
        let asked_by_person = request.pipeline_id.and_then(|page| self.opening.get(&page));
        if asked_by_person.is_none() && request.destination == Destination::Document {
            // Servo says this about every frame that moves on to another page by itself.
            request.destination = Destination::IFrame;
        }
        client.network_partition_key = if request.destination == Destination::Document {
            if let Some(site) = site(&address.origin()) {
                self.tabs.retain(|tab| *tab != site);
                self.tabs.push(site);
            }
            match &client.origin {
                Origin::Origin(asked_by) if asked_by_person == Some(&false) => {
                    Some(Site::from_origin(asked_by))
                }
                _ => None,
            }
        } else {
            let noted = client.network_partition_key.as_ref().and_then(host).cloned();
            Some(Site::Tuple { scheme: "https".to_owned(), host: self.tab(noted).clone() })
        };
        true
    }

    fn storage_origin(&self, origin: ImmutableOrigin) -> ImmutableOrigin {
        let own = site(&origin);
        let tab = self.tab(own.clone());
        match origin {
            ImmutableOrigin::Tuple(scheme, host, port) if own.as_ref() != Some(tab) => {
                // Nobody can own a website with this scheme.
                let host = format!("{}._in_.{}", name(&host), name(tab));
                ImmutableOrigin::Tuple(format!("{scheme}+inside"), Host::Domain(host), port)
            }
            origin => origin,
        }
    }
}

/// Describes a page about which only its origin is known.
pub(crate) fn client(origin: Origin) -> RequestClient {
    RequestClient {
        preloaded_resources: PreloadedResources::default(),
        policy_container: Arc::default(),
        origin,
        is_nested_browsing_context: false,
        insecure_requests_policy: InsecureRequestsPolicy::DoNotUpgrade,
        upgrade_insecure_navigations_set: HashSet::new(),
        has_trustworthy_ancestor_origin: false,
        network_partition_key: None,
    }
}

type Routed<T> = servo_base::generic_channel::RoutedReceiver<T>;

/// The host in letters that are allowed in a domain.
fn name(host: &Host) -> String {
    match host {
        Host::Ipv6(address) => address.to_string().replace(':', "-"),
        host => host.to_string(),
    }
}

fn new_channel<T>() -> (GenericSender<T>, GenericReceiver<T>)
where
    T: serde::Serialize + for<'de> serde::Deserialize<'de>,
{
    channel().expect("can create a channel")
}

/// For features that are off. Pages can't use them, so nobody listens.
fn nowhere<T>() -> GenericSender<T>
where
    T: serde::Serialize + for<'de> serde::Deserialize<'de>,
{
    new_channel().0
}

#[cfg(test)]
mod tests {
    use net_traits::{CookieSource, FetchChannels};
    use servo_base::id::{TEST_PIPELINE_ID, TEST_WEBVIEW_ID};
    use storage_traits::webstorage_thread::WebStorageType;

    use super::*;
    use crate::test_requests::{origin, request, site as noted, url};

    const NEWS: &str = "https://www.news.example/";
    const SHOP: &str = "https://shop.example/";
    const WIDGET: &str = "https://widget.example/";

    /// What the gate notes on a request, or `None` if it refuses the request.
    fn note(gate: &Gate, request: RequestBuilder) -> Option<Option<Site>> {
        let message = CoreResourceMsg::Fetch(request, FetchChannels::Prefetch);
        match gate.check_network(message)? {
            CoreResourceMsg::Fetch(request, _) => Some(request.client?.network_partition_key),
            other => panic!("the gate turned a request into {other:?}"),
        }
    }

    fn new_gate(tab: Option<Host>) -> Gate {
        let gate = Gate::new(tab);
        gate.add_tab(TEST_WEBVIEW_ID);
        gate
    }

    /// A process that shows a page of `address` in the tab.
    fn in_tab(address: &str) -> Gate {
        let gate = new_gate(None);
        gate.open_in_tab(TEST_PIPELINE_ID, true);
        assert_eq!(note(&gate, request(address, Destination::Document, address)), Some(None));
        gate
    }

    /// A process that shows a page of the widget inside a page of `tab`.
    fn widget_in(tab: &str) -> Gate {
        new_gate(Some(in_tab(tab).tab_around(&url(tab))))
    }

    #[test]
    fn a_page_in_a_tab_is_marked_with_who_asked_for_it() {
        let gate = new_gate(None);
        gate.open_in_tab(TEST_PIPELINE_ID, false);
        let page = request(NEWS, Destination::Document, SHOP);
        assert_eq!(note(&gate, page), Some(Some(noted(SHOP))));
        gate.open_in_tab(TEST_PIPELINE_ID, true);
        assert_eq!(note(&gate, request(NEWS, Destination::Document, SHOP)), Some(None));
    }

    #[test]
    fn everything_else_is_marked_with_the_site_in_the_tab() {
        let picture = || request(WIDGET, Destination::Image, NEWS);
        assert_eq!(note(&in_tab(NEWS), picture()), Some(Some(noted(NEWS))));
        assert_eq!(note(&widget_in(NEWS), picture()), Some(Some(noted(NEWS))));
        let mut without_client = picture();
        without_client.client = None;
        assert_eq!(note(&in_tab(NEWS), without_client.clone()), Some(Some(noted(NEWS))));
        without_client.origin = Origin::Client;
        assert_eq!(note(&in_tab(NEWS), without_client), None);
        // The page itself has no say in this.
        let mut lie = picture();
        lie.client.as_mut().unwrap().network_partition_key = Some(noted(WIDGET));
        assert_eq!(note(&widget_in(NEWS), lie), Some(Some(noted(NEWS))));
    }

    #[test]
    fn only_a_page_in_a_tab_counts_as_one() {
        let message = CoreResourceMsg::Fetch(
            request(WIDGET, Destination::Document, WIDGET),
            FetchChannels::Prefetch,
        );
        let Some(CoreResourceMsg::Fetch(request, _)) = widget_in(NEWS).check_network(message)
        else {
            panic!("a frame can't move on to another page");
        };
        assert_eq!(request.destination, Destination::IFrame);
        assert_eq!(request.client.unwrap().network_partition_key, Some(noted(NEWS)));
    }

    #[test]
    fn a_page_cant_ask_in_the_name_of_another_tab() {
        let gate = Gate::new(None);
        gate.open_in_tab(TEST_PIPELINE_ID, true);
        let page = || request(NEWS, Destination::Document, NEWS);
        assert_eq!(note(&gate, page()), None);
        gate.add_tab(TEST_WEBVIEW_ID);
        assert_eq!(note(&gate, page()), Some(None));
    }

    #[test]
    fn scripts_reach_only_the_cookies_of_the_site_in_the_tab() {
        let ask = |gate: &Gate, address: &str| {
            let (reply, answer) = new_channel();
            let source = CookieSource::NonHTTP;
            let question = CoreResourceMsg::GetCookieStringForUrl(url(address), reply, source);
            let went_on = gate.check_network(question).is_some();
            // Whoever is refused gets an answer at once, or the page would wait forever.
            assert!(went_on || answer.recv().unwrap().is_none());
            let new_cookie = CoreResourceMsg::SetCookiesForUrl(url(address), Vec::new(), source);
            assert_eq!(gate.check_network(new_cookie).is_some(), went_on);
            went_on
        };
        assert!(ask(&in_tab(NEWS), NEWS));
        assert!(ask(&in_tab(NEWS), "https://sport.news.example/"));
        assert!(!ask(&in_tab(NEWS), SHOP));
        assert!(!ask(&widget_in(NEWS), WIDGET));
    }

    #[test]
    fn a_widget_stores_things_separately_on_every_site() {
        let stores = |gate: &Gate, address: &str| {
            let (reply, _answer) = new_channel();
            let kind = WebStorageType::Local;
            let message =
                WebStorageThreadMsg::Length(reply, kind, TEST_WEBVIEW_ID, origin(address));
            match gate.check_storage(message) {
                Some(WebStorageThreadMsg::Length(_, _, _, origin)) => origin,
                other => panic!("the gate turned a message into {other:?}"),
            }
        };
        let own = stores(&in_tab(WIDGET), WIDGET);
        assert_eq!(own, origin(WIDGET));
        let [in_news, in_shop] = [NEWS, SHOP].map(|tab| stores(&widget_in(tab), WIDGET));
        assert_eq!(in_news, stores(&widget_in("https://sport.news.example/"), WIDGET));
        assert!(in_news != own && in_shop != own && in_news != in_shop);
        // Different parts of the widget's site stay apart too.
        assert_ne!(in_news, stores(&widget_in(NEWS), "https://a.widget.example/"));
        assert_ne!(in_news, stores(&widget_in(NEWS), "https://widget.example:444/"));
        // A site without a name.
        let [first, second] = [(); 2].map(|()| stores(&widget_in("data:text/html,"), WIDGET));
        assert!(first != second && first != own);
        // A real website can't pretend to be one of these.
        let fake = "https://widget.example._in_.news.example/";
        assert_ne!(in_news, stores(&in_tab(fake), fake));
    }

    #[test]
    fn a_page_cant_give_orders_to_the_whole_browser() {
        let gate = in_tab(NEWS);
        let (reply, _answer) = new_channel();
        assert!(gate.check_network(CoreResourceMsg::ListCookies(reply)).is_none());
        assert!(gate.check_network(CoreResourceMsg::DeleteCookies(None, None)).is_none());
        assert!(gate.check_network(CoreResourceMsg::ClearCache(None)).is_none());
        let (reply, _answer) = new_channel();
        assert!(gate.check_storage(WebStorageThreadMsg::Exit(reply)).is_none());
        let (reply, _answer) = new_channel();
        let list = WebStorageThreadMsg::ListOrigins(reply, WebStorageType::Local);
        assert!(gate.check_storage(list).is_none());
    }
}
