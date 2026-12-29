//! Stands between a page process and the network and storage.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;

use crossbeam_channel::{Receiver, RecvError, never, select};
use hedgewren_sound::Connection;
use hedgewren_sound::mixer::Desk;
use http::{Method, StatusCode};
use log::warn;
use net_traits::blob_url_store::BlobURLStoreError;
use net_traits::filemanager_thread::FileManagerThreadMsg;
use net_traits::pub_domains::Site;
use net_traits::request::{
    Destination, InsecureRequestsPolicy, Origin, PreloadedResources, RedirectMode, Request,
    RequestBuilder, RequestClient, RequestMode,
};
use net_traits::response::Response;
use net_traits::{CookieSource, CoreResourceMsg, FetchChannels, ReferrerPolicy, ResourceThreads};
use profile_traits::mem::ProfilerChan;
use servo_base::generic_channel::{GenericReceiver, GenericSend, GenericSender, channel};
use servo_base::id::{HistoryStateId, PipelineId, WebViewId};
use servo_url::{Host, ImmutableOrigin, ServoUrl};
use storage_traits::StorageThreads;
use storage_traits::webstorage_thread::{WebStorageThreadMsg, WebStorageType};
use uuid::Uuid;

use crate::home::is_at_home;
use crate::{apart, clean, early, fence, kept, running, site};

/// Servo's limit for how often an address may lead to another one.
const MOST_REDIRECTS: u32 = 20;

/// The gate of every page that is loading, for the network.
static LOADING: LazyLock<Mutex<HashMap<PipelineId, Gate>>> = LazyLock::new(Mutex::default);

/// The gate of every page that has a process.
static PAGES: LazyLock<Mutex<HashMap<PipelineId, Gate>>> = LazyLock::new(Mutex::default);

/// The site that every history entry belongs to, because Servo's names for them are easy to guess.
static HISTORY: LazyLock<Mutex<HashMap<HistoryStateId, Host>>> = LazyLock::new(Mutex::default);

/// The sites whose scripts the person allows to become machine code.
static FAST_SITES: LazyLock<Mutex<HashSet<Host>>> = LazyLock::new(Mutex::default);

/// Sets the sites whose scripts may become machine code while they run. The browser then starts a
/// new process for the next page of a site that got or lost this.
pub fn allow_fast_scripts<'a>(sites: impl IntoIterator<Item = &'a str>) {
    *lock(&FAST_SITES) = sites.into_iter().filter_map(|site| Host::parse(site).ok()).collect();
}

/// Who checks for a website whether someone is a person, with a page inside that website. They let
/// the computer calculate for a moment. Without WebAssembly, that takes half a minute, and the website
/// has given up by then:
///
/// - hCaptcha, for example when someone signs in to Claude.
const CHECKS: [&str; 1] = ["hcaptcha.com"];

/// Which websites may have checks in them that use WebAssembly.
static CHECKED: LazyLock<Mutex<Checked>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct Checked {
    checks: HashSet<Host>,
    /// Whether all websites may. Otherwise only those with fast scripts.
    is_usual: bool,
    except: HashSet<Host>,
}

impl Checked {
    /// Whether pages of `own` check for the website in the tab whether someone is a person.
    fn has(&self, own: Option<&Host>, tab: &Tab) -> bool {
        own.is_some_and(|own| *own != tab.site && self.checks.contains(own))
            && !self.except.contains(&tab.site)
            && (self.is_usual || tab.has_fast_scripts)
    }
}

/// Sets which websites may have checks in them that use WebAssembly: `usually` all of them, `except`
/// for some, or only those with fast scripts. `more` are sites that count as checks, for tests.
pub fn allow_checks(usually: bool, except: &[String], more: &[&str]) {
    let parse = |site: &str| Host::parse(site).ok();
    *lock(&CHECKED) = Checked {
        checks: CHECKS.iter().chain(more).filter_map(|site| parse(site)).collect(),
        is_usual: usually,
        except: except.iter().filter_map(|site| parse(site)).collect(),
    };
}

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tab {
    pub site: Host,
    /// Whether scripts of this site may become machine code in this tab.
    pub has_fast_scripts: bool,
}

impl Tab {
    /// For a page of this site that opens in a tab.
    pub fn new(site: Host) -> Self {
        Self { has_fast_scripts: lock(&FAST_SITES).contains(&site), site }
    }
}

/// Decides what one page process may ask the network and the storage for.
///
/// All pages in a process belong to the same site. So whatever the process says about itself, it
/// gets only what belongs to that site.
#[derive(Clone)]
pub struct Gate {
    /// The number of the page process. No other one ever has it.
    pub(crate) number: u64,
    pages: Arc<Mutex<Pages>>,
}

/// The pages in one page process.
struct Pages {
    /// The site that these pages belong to. Pages without an address, such as `data:` pages,
    /// have none.
    own: Option<Host>,
    /// The site in the tab.
    tab: Tab,
    /// Stands for a site that has no name. Every process has its own one.
    nameless: Host,
    /// The side of these pages, if they are clean ones.
    clean: Option<u64>,
    /// Whether these pages check for the website in the tab whether someone is a person, and may use
    /// WebAssembly for that.
    is_check: bool,
    /// Servo's names for the tabs that these pages are in.
    tab_names: HashSet<WebViewId>,
    /// The tabs that these pages opened, and from which tab. What was stored for that one still has to
    /// be copied.
    opened: HashMap<WebViewId, WebViewId>,
    loading: HashMap<PipelineId, Loading>,
    /// The tab that each page is in.
    places: HashMap<PipelineId, WebViewId>,
    /// The pages that came after a form, but whose address didn't get what the form sent.
    without_form: HashSet<PipelineId>,
    /// Ends the script that is running in the process.
    stop: Option<GenericSender<()>>,
    /// Runs when a page that is loading turns out to belong to another site.
    on_move: Arc<dyn Fn(Move) + Send + Sync>,
}

/// What the browser wants a page process to load.
#[derive(Clone, Debug)]
pub struct Load {
    pub address: ServoUrl,
    /// Whether the page fills a tab. Otherwise it is part of another page.
    pub in_tab: bool,
    /// Whether the person asked for it. If not, a website did.
    pub asked_by_person: bool,
    /// Whether it may do less than other pages, because a page that led to it said so.
    pub is_sandboxed: bool,
    pub way: Way,
}

/// The addresses that led to the address of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Way {
    pub redirects: u32,
    /// Whether one of them is on the internet. Its owner chose where to go from there.
    pub is_from_outside: bool,
    /// Whether one of them took what a form sent, so that nobody after it gets that.
    pub is_without_form: bool,
}

struct Loading {
    load: Load,
    /// Whether the page process has asked for the address.
    is_asked: bool,
}

/// A page that has to go on loading in another process.
#[derive(Debug)]
pub struct Move {
    pub page: PipelineId,
    /// The address that led away. That is the same one if the page is already here.
    pub from: ServoUrl,
    pub to: ServoUrl,
    /// Whether the page is already here and the network keeps it for the new process.
    pub is_here: bool,
    /// Whether nobody may know the page who knew what was in its tab before.
    pub is_apart: bool,
    /// The addresses that led to `to`.
    pub way: Way,
    pub referrer: Option<ServoUrl>,
    pub referrer_policy: ReferrerPolicy,
}

/// What to do with the answer to a request for a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// The page may have it.
    Show,
    /// The page moves to another process, so this one gets nothing.
    Move,
    /// The page moves to another process, too, but it is already here. Once the network keeps it for
    /// that process, it calls [`hand_over`].
    HandOver,
    /// Too many addresses led to each other.
    GiveUp,
    /// The page doesn't want to be in a tab like this one.
    Refuse,
}

impl Gate {
    /// For a new process with pages of the site of `address`. `tab` is what the tab shows, or
    /// `None` if that is a page without an address in this process. `clean` is the side of the tab,
    /// if it is a clean one.
    pub fn new(
        address: &ServoUrl,
        tab: Option<Tab>,
        clean: Option<u64>,
        on_move: impl Fn(Move) + Send + Sync + 'static,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let own = site(&address.origin());
        let nameless = Host::Domain(Uuid::new_v4().simple().to_string());
        let tab = tab.unwrap_or_else(|| Tab::new(own.clone().unwrap_or_else(|| nameless.clone())));
        let pages = Pages {
            is_check: clean.is_none() && lock(&CHECKED).has(own.as_ref(), &tab),
            tab,
            own,
            nameless,
            clean,
            tab_names: HashSet::new(),
            opened: HashMap::new(),
            loading: HashMap::new(),
            places: HashMap::new(),
            without_form: HashSet::new(),
            stop: None,
            on_move: Arc::new(on_move),
        };
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        Self { number, pages: Arc::new(Mutex::new(pages)) }
    }

    /// Announces that a page in this process belongs to a tab. The browser shows what comes of
    /// a request in the tab that the request names, so a page may only name its own.
    pub fn add_tab(&self, name: WebViewId) {
        self.pages().tab_names.insert(name);
    }

    /// Announces a tab that a page in the tab `from` opened. Pages in this process fill it at first.
    pub fn add_opened_tab(&self, name: WebViewId, from: WebViewId) {
        let mut pages = self.pages();
        pages.tab_names.insert(name);
        pages.opened.insert(name, from);
    }

    /// Whether these pages are in this tab.
    pub fn has_tab(&self, name: WebViewId) -> bool {
        self.pages().tab_names.contains(&name)
    }

    /// Whether these pages fill the tab that they are in. What a page of another website inside
    /// the tab says would look as if the website in the tab said it.
    pub fn fills_tab(&self) -> bool {
        let pages = self.pages();
        pages.name() == pages.tab.site
    }

    /// Servo's names for all the tabs that these pages are or were in.
    pub(crate) fn tabs(&self) -> HashSet<WebViewId> {
        self.pages().tab_names.clone()
    }

    /// The site of these pages in letters, if they have an address.
    pub(crate) fn site(&self) -> Option<String> {
        self.pages().own.as_ref().map(Host::to_string)
    }

    /// Announces the number that the system gave the process.
    pub fn note_process(&self, process: u32) {
        running::note_process(self.number, process);
    }

    /// Announces in which tab a page is, so that its sound belongs to that one.
    pub fn place(&self, page: PipelineId, tab: WebViewId) {
        self.pages().places.insert(page, tab);
    }

    /// The tab that a page is in, by Servo's name for the page in two numbers. Clean pages have none,
    /// because nobody should hear them.
    fn place_of(&self, page: (u32, u32)) -> Option<WebViewId> {
        let pages = self.pages();
        let is_it = |id: &PipelineId| (id.namespace_id.0, id.index.0.get()) == page;
        pages
            .places
            .iter()
            .find(|(id, _)| is_it(id))
            .map(|(_, tab)| *tab)
            .filter(|_| pages.clean.is_none())
    }

    /// Announces that a page runs in this process.
    pub fn add_page(&self, page: PipelineId) {
        lock(&PAGES).insert(page, self.clone());
    }

    /// Whether this process may draw a page. The browser may not have heard of a new page yet,
    /// so this refuses only pages that run in another process.
    pub fn may_draw(&self, page: PipelineId) -> bool {
        lock(&PAGES).get(&page).is_none_or(|owner| owner.number == self.number)
    }

    /// Announces a page that will load in this process. The process may ask only for pages that
    /// the browser announced.
    pub fn open(&self, page: PipelineId, load: Load) {
        self.add_page(page);
        self.pages().loading.insert(page, Loading { load, is_asked: false });
        lock(&LOADING).insert(page, self.clone());
    }

    /// Whether the page came after a form, but its address didn't get what the form sent. Then it
    /// doesn't get that later either, when someone goes back to it.
    pub fn is_without_form(&self, page: PipelineId) -> bool {
        self.pages().without_form.contains(&page)
    }

    /// What the tab shows that these pages are in.
    pub fn tab(&self) -> Tab {
        self.pages().tab.clone()
    }

    /// The site of these pages, unless they are inside a tab of another one.
    fn own_tab(&self) -> Option<Host> {
        let pages = self.pages();
        pages.own.clone().filter(|_| pages.is_in_tab())
    }

    /// Whether scripts in this process may become machine code. Pages of another site inside the
    /// tab never get this, and clean pages don't either, because nobody watches them.
    pub fn has_fast_scripts(&self) -> bool {
        let pages = self.pages();
        pages.tab.has_fast_scripts && pages.is_in_tab() && pages.clean.is_none()
    }

    /// Whether scripts in this process may use WebAssembly, which becomes machine code too. A check
    /// inside a website gets only this, and no JIT for its scripts.
    pub fn has_web_assembly(&self) -> bool {
        self.has_fast_scripts() || self.pages().is_check
    }

    /// Whether the person took the machine code back from this site after the process started.
    pub fn is_outdated(&self) -> bool {
        if self.has_fast_scripts() {
            return !lock(&FAST_SITES).contains(&self.tab().site);
        }
        let pages = self.pages();
        pages.is_check && !lock(&CHECKED).has(pages.own.as_ref(), &pages.tab)
    }

    /// Whether these pages may say that this is their address or origin.
    pub fn owns(&self, origin: &ImmutableOrigin) -> bool {
        // Nobody can guess an origin without a name, and it opens no doors.
        !origin.is_tuple() || self.pages().owns(origin)
    }

    /// Whether these pages may say that a page of `origin` asked for a page inside them.
    ///
    /// Pages of the site in the tab may say anything. That a page of another site asked gives a
    /// request fewer rights and not more.
    pub fn may_pass_on(&self, origin: &ImmutableOrigin) -> bool {
        let pages = self.pages();
        pages.is_in_tab() || site(origin).as_ref() != Some(&pages.tab.site)
    }

    /// The origin to use for what a page stores. Every tab site gets its own one for a website
    /// that is part of it.
    pub fn storage_origin(&self, origin: ImmutableOrigin) -> ImmutableOrigin {
        self.pages().storage_origin(origin)
    }

    /// Returns the connections for the page process. They lead through this gate.
    ///
    /// `orders` brings what the process tells the rest of the browser, and `pass_on` gets it.
    pub fn connect<T>(
        &self,
        network: ResourceThreads,
        storage: StorageThreads,
        orders: GenericReceiver<T>,
        pass_on: impl Fn(T) + Send + 'static,
    ) -> (ResourceThreads, StorageThreads, ProfilerChan, Connection)
    where
        T: Send + 'static + serde::Serialize + for<'de> serde::Deserialize<'de>,
    {
        let clean = self.pages().clean;
        // What the person's own tabs stored stays with them.
        let own_tab = self.own_tab().filter(|_| clean.is_none());
        if let Some(site) = &own_tab {
            kept::bring_back(site, &storage);
        }
        let (to_network, from_network) = new_channel();
        let (to_storage, from_storage) = new_channel();
        let (to_profiler, from_profiler) = new_channel();
        let (sound, from_sound, to_line) = hedgewren_sound::connect();
        let desk = Desk::new(self.number, to_line);
        running::begin(self);
        let gate = self.clone();
        let mut from_network = from_network.route_preserving_errors();
        let mut from_storage = from_storage.route_preserving_errors();
        let mut orders = orders.route_preserving_errors();
        let mut from_profiler = from_profiler.route_preserving_errors();
        let mut from_sound = from_sound.route_preserving_errors();
        let watch = move || {
            let mut open = 5;
            while open > 0 {
                select! {
                    recv(from_network) -> message => {
                        if let Some(message) = read(message, &mut from_network, &mut open)
                            && let Some(message) = gate.check_network(message)
                        {
                            clean::pass_on(clean, || {
                                let _ = network.send(message);
                            });
                        }
                    },
                    recv(from_storage) -> message => {
                        if let Some(message) = read(message, &mut from_storage, &mut open)
                            && let Some(message) = gate.check_storage(message)
                        {
                            let changed = own_tab.as_ref().filter(|_| changes(&message));
                            clean::pass_on(clean, || {
                                let _ = storage.send(message);
                            });
                            if let Some(site) = changed {
                                kept::storage_changed(site);
                            }
                        }
                    },
                    recv(orders) -> message => {
                        if let Some(message) = read(message, &mut orders, &mut open) {
                            pass_on(message);
                        }
                    },
                    recv(from_profiler) -> message => {
                        if let Some(message) = read(message, &mut from_profiler, &mut open) {
                            running::hear(gate.number, message);
                        }
                    },
                    recv(from_sound) -> order => {
                        if let Some(order) = read(order, &mut from_sound, &mut open) {
                            desk.take(order, |page| gate.place_of(page));
                        }
                    },
                }
            }
            running::end(gate.number);
            let mine = |_: &PipelineId, other: &mut Gate| other.number != gate.number;
            lock(&LOADING).retain(mine);
            lock(&PAGES).retain(mine);
        };
        // A thread for every page process, so that a slow one can't hold up the others.
        thread::Builder::new().name("Gate".into()).spawn(watch).expect("can start a thread");
        let storage = StorageThreads::new(nowhere(), nowhere(), to_storage, nowhere());
        (ResourceThreads::new(to_network), storage, ProfilerChan(to_profiler), sound)
    }

    /// Returns what may go on to the network, or `None` if nothing may.
    pub(crate) fn check_network(&self, mut message: CoreResourceMsg) -> Option<CoreResourceMsg> {
        use CoreResourceMsg::*;
        let allowed = match &mut message {
            Fetch(request, channels) => {
                let address = request.url.url();
                let is_early = matches!(channels, FetchChannels::Prefetch);
                self.note(request, &address) && (!is_early || early::add_policies(request))
            }
            FetchRedirect(request, answer, _) => match &answer.location_url {
                Some(Ok(address)) => {
                    // Only the network says that one address leads to another.
                    request.mode == RequestMode::Navigate && self.note(request, address)
                }
                _ => false,
            },
            // Scripts read and write the cookies of their own page this way.
            GetCookieStringForUrl(address, reply, source) => {
                *source = CookieSource::NonHTTP;
                let allowed = self.pages().may_use_cookies(address);
                if !allowed {
                    let _ = reply.send(None);
                }
                // The page got its answer, so there is nothing to warn about.
                return allowed.then_some(message);
            }
            SetCookiesForUrl(address, _, source) => {
                *source = CookieSource::NonHTTP;
                return self.pages().may_use_cookies(address).then_some(message);
            }
            SetHistoryState(entry, _) => {
                let name = self.pages().name();
                *lock(&HISTORY).entry(*entry).or_insert_with(|| name.clone()) == name
            }
            GetHistoryState(entry, reply) => {
                let name = self.pages().name();
                let allowed = lock(&HISTORY).get(entry) == Some(&name);
                if !allowed {
                    let _ = reply.send(None);
                }
                return allowed.then_some(message);
            }
            RemoveHistoryStates(entries) => {
                let name = self.pages().name();
                let mut history = lock(&HISTORY);
                entries.retain(|entry| history.get(entry) == Some(&name));
                history.retain(|entry, _| !entries.contains(entry));
                true
            }
            ToFileManager(message) => self.check_files(message),
            TotalSizeOfInFlightKeepAliveRecords(page, _) => self.may_draw(*page),
            // Nobody can guess the names of requests.
            Cancel(_) => true,
            // The rest is for the browser itself or belongs to features that are off.
            _ => false,
        };
        if !allowed {
            warn!("Refused what a page asked the network for");
        }
        allowed.then_some(message)
    }

    /// Whether these pages may ask this about files. They get a file of the person only if the person
    /// chose it, and whatever a page makes up itself belongs to its own site.
    fn check_files(&self, message: &mut FileManagerThreadMsg) -> bool {
        use FileManagerThreadMsg::*;
        match message {
            SelectFiles(id, request, _) => {
                // With these two, Servo would hand over any file without asking anyone. They are
                // for its own tests.
                request.accept_current_paths_for_testing = false;
                request.current_paths.clear();
                self.has_tab(id.webview_id) && self.owns(&request.origin)
            }
            ReadFile(_, _, origin) | PromoteMemory(_, _, _, origin) => self.owns(origin),
            // A page waits for these answers.
            AddSlicedURLEntry(_, _, reply, origin) => {
                let allowed = self.owns(origin);
                if !allowed {
                    let _ = reply.send(Err(BlobURLStoreError::InvalidOrigin));
                }
                allowed
            }
            DecRef(_, origin, reply)
            | ActivateBlobURL(_, reply, origin)
            | RevokeBlobURL(_, origin, reply) => {
                let allowed = self.owns(origin);
                if !allowed {
                    let _ = reply.send(Err(BlobURLStoreError::InvalidOrigin));
                }
                allowed
            }
            GetTokenForFile(..) | RevokeTokenForFile(..) => true,
        }
    }

    /// Returns what may go on to the storage, or `None` if nothing may.
    pub(crate) fn check_storage(
        &self,
        mut message: WebStorageThreadMsg,
    ) -> Option<WebStorageThreadMsg> {
        use WebStorageThreadMsg::*;
        match &mut message {
            Length(_, _, tab, origin)
            | Key(_, _, tab, origin, _)
            | Keys(_, _, tab, origin)
            | GetItem(_, _, tab, origin, _)
            | SetItem(_, _, tab, origin, _, _)
            | RemoveItem(_, _, tab, origin, _)
            | Clear(_, _, tab, origin) => {
                // Some things are stored for a single tab.
                if !self.has_tab(*tab) {
                    warn!("Refused what a page asked the storage for in another tab");
                    return None;
                }
                *origin = self.storage_origin(origin.clone());
            }
            // This replaces everything that the tab `dest` has, also of other websites. So it works only
            // once, right after a page opened that tab.
            Clone { src, dest, .. } => {
                let mut pages = self.pages();
                if !pages.tab_names.contains(src) || pages.opened.remove(dest) != Some(*src) {
                    warn!("Refused to copy what is stored for a tab");
                    return None;
                }
            }
            // The rest is for the browser itself.
            ListOrigins(..) | ClearDataForSites(..) | Exit(_) | CollectMemoryReport(_) => {
                warn!("Refused what a page asked the storage for");
                return None;
            }
        }
        Some(message)
    }

    /// Writes on the request what the rest of the browser needs to know. Returns whether the request
    /// makes sense.
    fn note(&self, request: &mut RequestBuilder, address: &ServoUrl) -> bool {
        fence::may_ask(self.number, request.pipeline_id) && self.pages().note_tab(request, address)
    }

    /// Uses this to end a script that runs in the process.
    pub fn use_stop(&self, stop: GenericSender<()>) {
        self.pages().stop = Some(stop);
    }

    fn pages(&self) -> MutexGuard<'_, Pages> {
        lock(&self.pages)
    }
}

/// Whether this changes something that outlasts the tab.
fn changes(message: &WebStorageThreadMsg) -> bool {
    use WebStorageThreadMsg::*;
    let (SetItem(_, kind, ..) | RemoveItem(_, kind, ..) | Clear(_, kind, ..)) = message else {
        return false;
    };
    *kind == WebStorageType::Local
}

/// Decides what happens with the answer to a request for a page. The network asks this before it
/// tells the page process anything.
///
/// A page that belongs to another site than its process moves to a process of that site. Its
/// cookies may have been sent along, so the answer is none of the old site's business.
pub fn after(request: &Request, response: &Response) -> Next {
    let Some(page) = request.pipeline_id.filter(|_| request.mode == RequestMode::Navigate) else {
        return Next::Show;
    };
    let Some(gate) = lock(&LOADING).get(&page).cloned() else { return Next::Show };
    let mut pages = gate.pages();
    let answer = response.actual_response();
    let in_tab = pages.loading.get(&page).filter(|page| page.load.in_tab);
    if in_tab.is_some_and(|asked| !apart::hears(page, response, asked.load.is_sandboxed)) {
        return Next::Refuse;
    }
    let to = match &answer.location_url {
        // The page process goes on only with these.
        Some(Ok(to)) if matches!(to.scheme(), "http" | "https") => to.clone(),
        _ if apart::leaves(page) => return Next::HandOver,
        _ => {
            pages.loading.remove(&page);
            lock(&LOADING).remove(&page);
            fence::uses(request);
            return Next::Show;
        }
    };
    let Some(loading) = pages.loading.get_mut(&page) else { return Next::Show };
    let from = request.current_url();
    loading.load.way.redirects += 1;
    loading.load.way.is_from_outside |=
        !from.host().is_some_and(|host| is_at_home(&host.to_owned()));
    let status = answer.status.try_code().unwrap_or(StatusCode::FOUND);
    loading.load.way.is_without_form |= keeps_form(status, &request.method);
    let way = loading.load.way;
    if way.redirects > MOST_REDIRECTS {
        return Next::GiveUp;
    }
    loading.load.address = to.clone();
    loading.is_asked = false;
    if way.is_without_form {
        pages.without_form.insert(page);
    }
    if pages.owns(&to.origin()) {
        return Next::Show;
    }
    pages.loading.remove(&page);
    lock(&LOADING).remove(&page);
    let on_move = pages.on_move.clone();
    drop(pages);
    on_move(Move {
        page,
        from,
        to,
        is_here: false,
        is_apart: apart::leaves(page),
        way,
        referrer: answer.referrer.clone(),
        referrer_policy: answer.referrer_policy,
    });
    Next::Move
}

/// Lets a page go on in a new process that nobody knows. The network keeps the answer for it.
pub fn hand_over(request: &Request, response: &Response) {
    let Some(page) = request.pipeline_id else { return };
    let Some(gate) = lock(&LOADING).remove(&page) else { return };
    let mut pages = gate.pages();
    let Some(loading) = pages.loading.remove(&page) else { return };
    let on_move = pages.on_move.clone();
    drop(pages);
    let answer = response.actual_response();
    let address = request.current_url();
    on_move(Move {
        page,
        from: address.clone(),
        to: address,
        is_here: true,
        is_apart: true,
        way: loading.load.way,
        referrer: answer.referrer.clone(),
        referrer_policy: answer.referrer_policy,
    });
}

/// Whether an address that leads on keeps what a form sent to it. The next one is only asked for its
/// page then. See step 12 of the [standard](https://fetch.spec.whatwg.org/#http-redirect-fetch).
fn keeps_form(status: StatusCode, method: &Method) -> bool {
    match status {
        StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND => method == Method::POST,
        StatusCode::SEE_OTHER => method != Method::GET && method != Method::HEAD,
        _ => false,
    }
}

/// Ends the script that is running in the process with this number. The pages stay.
pub(crate) fn stop_script(process: u64) {
    let gate = lock(&PAGES).values().find(|gate| gate.number == process).cloned();
    if let Some(stop) = gate.and_then(|gate| gate.pages().stop.clone()) {
        let _ = stop.send(());
    }
}

/// Whether an address on the internet led to the page that `request` asks for.
pub(crate) fn is_led_from_outside(request: &Request) -> bool {
    let gate = request.pipeline_id.and_then(|page| lock(&LOADING).get(&page).cloned());
    request.mode == RequestMode::Navigate
        && gate.is_some_and(|gate| {
            let page = request.pipeline_id.expect("has a gate");
            gate.pages().loading.get(&page).is_some_and(|page| page.load.way.is_from_outside)
        })
}

impl Pages {
    fn owns(&self, origin: &ImmutableOrigin) -> bool {
        self.own.is_some() && site(origin) == self.own
    }

    /// Whether these pages belong to the site in the tab.
    fn is_in_tab(&self) -> bool {
        self.own.as_ref() == Some(&self.tab.site)
    }

    fn may_use_cookies(&self, address: &ServoUrl) -> bool {
        self.is_in_tab() && self.owns(&address.origin())
    }

    /// The site, or a name that no other site has.
    fn name(&self) -> Host {
        self.own.as_ref().unwrap_or(&self.nameless).clone()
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
        // Servo leaves out the client for a few requests.
        if request.client.is_none() && matches!(request.origin, Origin::Client) {
            return false;
        }
        let client = request.client.get_or_insert_with(|| client(request.origin.clone()));
        let inside = Site::Tuple { scheme: "https".to_owned(), host: self.tab.site.clone() };

        if request.mode != RequestMode::Navigate {
            // A frame could move on with one of these, and it would look like a page.
            if matches!(
                request.destination,
                Destination::Document | Destination::IFrame | Destination::Frame
            ) {
                return false;
            }
            client.network_partition_key = Some(inside);
            return [&request.origin, &client.origin].into_iter().all(|origin| match origin {
                Origin::Origin(origin) => !origin.is_tuple() || self.owns(origin),
                Origin::Client => true,
            });
        }

        let Some(loading) = request.pipeline_id.and_then(|page| self.loading.get_mut(&page)) else {
            return false;
        };
        let load = &loading.load;
        if loading.is_asked || load.address != *address {
            return false;
        }
        loading.is_asked = true;
        // Otherwise the network would follow a redirect by itself, and the page of another site
        // would arrive in this process.
        request.redirect_mode = RedirectMode::Manual;
        if load.in_tab {
            request.destination = Destination::Document;
            client.network_partition_key = match &client.origin {
                Origin::Origin(asked_by) if !load.asked_by_person => {
                    Some(Site::from_origin(asked_by))
                }
                _ => None,
            };
        } else {
            if request.destination == Destination::Document {
                // Servo says this about every frame that moves on to another page by itself.
                request.destination = Destination::IFrame;
            }
            client.network_partition_key = Some(inside);
        }
        true
    }

    fn storage_origin(&self, origin: ImmutableOrigin) -> ImmutableOrigin {
        let is_own = self.owns(&origin);
        if let Some(side) = self.clean {
            return match origin {
                ImmutableOrigin::Tuple(scheme, host, port) => {
                    let (host, kind) = if is_own && self.is_in_tab() {
                        (name(&host), "")
                    } else {
                        let host = format!("{}.in-tab.{}", name(&host), name(&self.tab.site));
                        (host, if is_own { "-inside" } else { "-claimed" })
                    };
                    clean::origin(side, &host, kind, scheme, port)
                }
                origin => origin,
            };
        }
        match origin {
            ImmutableOrigin::Tuple(scheme, host, port) if !(is_own && self.is_in_tab()) => {
                // Nobody can own a website with this scheme.
                let kind = if is_own { "inside" } else { "claimed" };
                let host = format!("{}._in_.{}", name(&host), name(&self.tab.site));
                ImmutableOrigin::Tuple(format!("{scheme}+{kind}"), Host::Domain(host), port)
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

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns the message, or stops listening if there won't be any more.
fn read<T, E: std::fmt::Display>(
    message: Result<Result<T, E>, RecvError>,
    from: &mut Receiver<Result<T, E>>,
    open: &mut usize,
) -> Option<T> {
    match message {
        Ok(Ok(message)) => return Some(message),
        Ok(Err(error)) => warn!("A page sent something unreadable: {error}"),
        Err(_) => (*from, *open) = (never(), *open - 1),
    }
    None
}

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

    use std::sync::mpsc::{Receiver as Moves, channel as moves};

    use embedder_traits::{EmbedderControlId, FilePickerRequest};
    use net_traits::blob_url_store::{BlobBuf, UrlWithBlobClaim};
    use net_traits::response::ResponseInit;
    use net_traits::{FetchChannels, ResourceTimingType};
    use servo_base::generic_channel::GenericCallback;
    use servo_base::id::{PainterId, TEST_WEBVIEW_ID};
    use storage_traits::webstorage_thread::WebStorageType;

    use super::*;
    use crate::test_requests::{allow_names, origin, request, site as noted, url};
    use crate::{Asker, Cookies, headers_with_asker, is_stranger, learn};

    const NEWS: &str = "https://www.news.example/";
    const SHOP: &str = "https://shop.example/";
    const WIDGET: &str = "https://widget.example/";

    /// A page process, and the pages that moved away from it.
    struct Process {
        gate: Gate,
        moved: Moves<Move>,
    }

    impl Process {
        /// For pages of `own` inside a page of `tab`, or in the tab itself.
        fn new(own: &str, tab: Option<Tab>) -> Self {
            let (sender, moved) = moves();
            let on_move = move |page| sender.send(page).unwrap();
            let gate = Gate::new(&url(own), tab, None, on_move);
            gate.add_tab(TEST_WEBVIEW_ID);
            Self { gate, moved }
        }

        fn in_tab(own: &str) -> Self {
            Self::new(own, None)
        }

        fn inside(own: &str, tab: &str) -> Self {
            Self::new(own, Some(Self::in_tab(tab).gate.tab()))
        }

        /// Lets the process load a page of `address`, and returns the page's name.
        fn open(&self, address: &str, in_tab: bool, asked_by_person: bool) -> PipelineId {
            allow_names();
            let page = PipelineId::new();
            self.gate.open(page, load(address, in_tab, asked_by_person));
            page
        }

        /// What goes on to the network, or `None` if the gate refuses the request.
        fn ask(&self, request: RequestBuilder) -> Option<RequestBuilder> {
            let answers = FetchChannels::ResponseMsg(GenericCallback::new(|_| ()).unwrap());
            let message = CoreResourceMsg::Fetch(request, answers);
            match self.gate.check_network(message)? {
                CoreResourceMsg::Fetch(request, _) => Some(request),
                other => panic!("the gate turned a request into {other:?}"),
            }
        }

        fn note(&self, request: RequestBuilder) -> Option<Option<Site>> {
            Some(self.ask(request)?.client?.network_partition_key)
        }
    }

    /// A request for a page.
    fn navigate(page: PipelineId, address: &str, asked_by: &str) -> RequestBuilder {
        let request = request(address, Destination::Document, asked_by);
        request.mode(RequestMode::Navigate).pipeline_id(Some(page))
    }

    /// An answer that leads to another address.
    fn load(address: &str, in_tab: bool, asked_by_person: bool) -> Load {
        let way = Way::default();
        Load { address: url(address), in_tab, asked_by_person, is_sandboxed: false, way }
    }

    fn answer_of(headers: &[(&'static str, &str)]) -> Response {
        let mut answer = redirect(NEWS, NEWS);
        answer.location_url = None;
        for (name, value) in headers {
            answer.headers.insert(*name, value.parse().unwrap());
        }
        answer
    }

    fn redirect(from: &str, to: &str) -> Response {
        let answer = ResponseInit {
            url: url(from),
            location_url: Some(Ok(url(to))),
            headers: Default::default(),
            referrer: None,
            status_code: 302,
        };
        Response::from_init(answer, ResourceTimingType::Navigation)
    }

    #[test]
    fn only_the_website_in_the_tab_fills_it() {
        assert!(Process::in_tab(NEWS).gate.fills_tab());
        assert!(Process::inside("https://news.example/", NEWS).gate.fills_tab());
        assert!(!Process::inside(WIDGET, NEWS).gate.fills_tab());
        // A page without an address may be alone in a tab, or part of a page.
        assert!(Process::in_tab("data:text/html,hi").gate.fills_tab());
        assert!(!Process::inside("data:text/html,hi", NEWS).gate.fills_tab());
        assert!(!Process::inside("data:text/html,hi", "data:text/html,there").gate.fills_tab());
    }

    #[test]
    fn a_page_in_a_tab_is_marked_with_who_asked_for_it() {
        let process = Process::in_tab(NEWS);
        let page = process.open(NEWS, true, false);
        assert_eq!(process.note(navigate(page, NEWS, SHOP)), Some(Some(noted(SHOP))));
        let page = process.open(NEWS, true, true);
        assert_eq!(process.note(navigate(page, NEWS, SHOP)), Some(None));
    }

    #[test]
    fn everything_else_is_marked_with_the_site_in_the_tab() {
        let picture = |asked_by| request(WIDGET, Destination::Image, asked_by);
        let news = Process::in_tab(NEWS);
        let widget = Process::inside(WIDGET, NEWS);
        assert_eq!(news.note(picture(NEWS)), Some(Some(noted(NEWS))));
        assert_eq!(widget.note(picture(WIDGET)), Some(Some(noted(NEWS))));
        let mut without_client = picture(NEWS);
        without_client.client = None;
        assert_eq!(news.note(without_client.clone()), Some(Some(noted(NEWS))));
        without_client.origin = Origin::Client;
        assert_eq!(news.note(without_client), None);
        // Servo asks for the icon like this if a page names none.
        let mut icon = request("https://news.example/favicon.ico", Destination::Image, NEWS);
        icon.client = None;
        assert_eq!(news.note(icon), Some(Some(noted(NEWS))));
        // The page itself has no say in this.
        let mut lie = picture(WIDGET);
        lie.client.as_mut().unwrap().network_partition_key = Some(noted(WIDGET));
        assert_eq!(widget.note(lie), Some(Some(noted(NEWS))));
    }

    #[test]
    fn a_frame_doesnt_count_as_a_page_in_a_tab() {
        let process = Process::inside(WIDGET, NEWS);
        let page = process.open(WIDGET, false, false);
        let frame = process.ask(navigate(page, WIDGET, WIDGET)).unwrap();
        assert_eq!(frame.destination, Destination::IFrame);
        assert_eq!(frame.client.unwrap().network_partition_key, Some(noted(NEWS)));
    }

    #[test]
    fn only_a_check_inside_a_website_gets_web_assembly() {
        const CHECK: &str = "https://newassets.hcaptcha.com/captcha";
        allow_checks(true, &["shop.example".to_owned()], &[]);
        let has = |own, tab| Process::inside(own, tab).gate.has_web_assembly();
        assert!(has(CHECK, NEWS) && !has(CHECK, "https://shop.example/"));
        assert!(!has(WIDGET, NEWS) && !has("https://hcaptcha.com.example/", NEWS));
        let gate = Process::inside(CHECK, NEWS).gate;
        assert!(!gate.has_fast_scripts() && !gate.is_outdated());
        assert!(!Process::in_tab(CHECK).gate.has_web_assembly());
        let clean = Gate::new(&url(CHECK), Some(Process::in_tab(NEWS).gate.tab()), Some(1), |_| ());
        assert!(!clean.has_web_assembly());
        // A process that is running keeps it, so nobody may go back to its pages.
        allow_checks(false, &[], &[]);
        assert!(gate.has_web_assembly() && gate.is_outdated() && !has(CHECK, NEWS));
    }

    #[test]
    fn a_page_cant_ask_in_the_name_of_another_tab() {
        let gate = Gate::new(&url(NEWS), None, None, |_| ());
        let process = Process { gate, moved: moves().1 };
        let page = process.open(NEWS, true, true);
        assert_eq!(process.note(navigate(page, NEWS, NEWS)), None);
        process.gate.add_tab(TEST_WEBVIEW_ID);
        assert_eq!(process.note(navigate(page, NEWS, NEWS)), Some(None));
    }

    #[test]
    fn a_hacked_page_gets_no_page_that_the_browser_didnt_open() {
        let process = Process::in_tab(NEWS);
        let page = process.open(NEWS, true, true);
        assert!(process.ask(navigate(page, SHOP, NEWS)).is_none());
        assert!(process.ask(navigate(PipelineId::new(), SHOP, NEWS)).is_none());
        // Nor one that only looks like something else, or the same one twice.
        for kind in [Destination::Document, Destination::IFrame, Destination::Frame] {
            assert!(process.ask(request(SHOP, kind, NEWS).pipeline_id(Some(page))).is_none());
        }
        assert!(process.ask(navigate(page, NEWS, NEWS)).is_some());
        assert!(process.ask(navigate(page, NEWS, NEWS)).is_none());
    }

    #[test]
    fn a_page_cant_let_the_network_follow_a_redirect() {
        let process = Process::in_tab(NEWS);
        for mode in [RedirectMode::Follow, RedirectMode::Error, RedirectMode::Manual] {
            let page = process.open(NEWS, true, true);
            let request = process.ask(navigate(page, NEWS, NEWS).redirect_mode(mode)).unwrap();
            assert_eq!(request.redirect_mode, RedirectMode::Manual);
        }
    }

    #[test]
    fn a_hacked_page_cant_say_that_another_site_asks() {
        let widget = Process::inside(WIDGET, SHOP);
        assert!(widget.ask(request(SHOP, Destination::None, SHOP)).is_none());
        let mut half_a_lie = request(SHOP, Destination::None, WIDGET);
        half_a_lie.client = Some(client(Origin::Origin(origin(SHOP))));
        assert!(widget.ask(half_a_lie).is_none());
        // The truth is fine, but brings no cookies.
        let truth = widget.ask(request(SHOP, Destination::None, WIDGET)).unwrap();
        assert_eq!(Cookies::of(&truth.build()), Cookies::None);

        for (process, claim, own, pass_on) in [
            (&widget, SHOP, false, false),
            (&widget, WIDGET, true, true),
            (&widget, NEWS, false, true),
            (&widget, "data:text/html,", true, true),
            (&Process::in_tab(SHOP), WIDGET, false, true),
        ] {
            assert_eq!(process.gate.owns(&origin(claim)), own, "{claim}");
            assert_eq!(process.gate.may_pass_on(&origin(claim)), pass_on, "{claim}");
        }
    }

    #[test]
    fn a_page_that_leads_to_another_site_moves() {
        let process = Process::in_tab(NEWS);
        let page = process.open(NEWS, true, true);
        let sports = "https://sport.news.example/";
        let asked = process.ask(navigate(page, NEWS, NEWS)).unwrap().build();
        assert_eq!(after(&asked, &redirect(NEWS, sports)), Next::Show);

        // Now the process may follow, but only to the address that the network saw.
        let follow = |to: &str| {
            let answer = ResponseInit {
                url: url(NEWS),
                location_url: Some(Ok(url(to))),
                headers: Default::default(),
                referrer: None,
                status_code: 302,
            };
            let nobody = GenericCallback::new(|_| ()).unwrap();
            let request = navigate(page, NEWS, NEWS);
            let message = CoreResourceMsg::FetchRedirect(request, answer, nobody);
            process.gate.check_network(message).is_some()
        };
        assert!(!follow(SHOP));
        assert!(follow(sports));
        assert!(!follow(sports));

        assert_eq!(after(&asked, &redirect(sports, SHOP)), Next::Move);
        let moved = process.moved.try_recv().unwrap();
        assert_eq!((moved.page, moved.to, moved.way.redirects), (page, url(SHOP), 2));
        assert!(!follow(SHOP));
        assert!(process.ask(navigate(page, SHOP, NEWS)).is_none());
    }

    #[test]
    fn what_a_form_sends_goes_no_further() {
        for (method, status, is_kept) in [
            (Method::POST, StatusCode::FOUND, true),
            (Method::POST, StatusCode::SEE_OTHER, true),
            (Method::POST, StatusCode::TEMPORARY_REDIRECT, false),
            (Method::PUT, StatusCode::FOUND, false),
            (Method::GET, StatusCode::SEE_OTHER, false),
        ] {
            let process = Process::in_tab(NEWS);
            let page = process.open(NEWS, true, true);
            let mut asked = process.ask(navigate(page, NEWS, NEWS)).unwrap().build();
            asked.method = method;
            let mut answer = redirect(NEWS, NEWS);
            answer.status = status.into();
            assert_eq!(after(&asked, &answer), Next::Show);
            assert_eq!(process.gate.is_without_form(page), is_kept, "{status}");
            // Even if the last address on the way would pass it on.
            asked.method = Method::GET;
            answer = redirect(NEWS, SHOP);
            answer.status = StatusCode::TEMPORARY_REDIRECT.into();
            assert_eq!(after(&asked, &answer), Next::Move);
            assert_eq!(process.moved.try_recv().unwrap().way.is_without_form, is_kept);
        }
    }

    #[test]
    fn a_page_in_a_sandbox_cant_be_alone() {
        const ALONE: (&str, &str) = ("cross-origin-opener-policy", "same-origin");
        const LIMITS: (&str, &str) = ("content-security-policy", "sandbox allow-scripts");
        for (is_sandboxed, headers, next) in [
            (true, vec![ALONE], Next::Refuse),
            (true, vec![LIMITS], Next::HandOver),
            (false, vec![ALONE], Next::Show),
            (false, vec![ALONE, LIMITS], Next::HandOver),
        ] {
            allow_names();
            let (process, page) = (Process::in_tab(NEWS), PipelineId::new());
            // The page before it is the same website, and has opened a window.
            let (first, friend) = (PipelineId::new(), PipelineId::new());
            let (news, window) = (url(NEWS).origin(), WebViewId::new(PainterId::next()));
            apart::begins(first, TEST_WEBVIEW_ID, None, None, &process.gate);
            let alone = answer_of(&[ALONE]);
            assert!(apart::hears(first, &alone, false));
            apart::opens(friend, window, first, &news, false, &process.gate);

            process.gate.open(page, Load { is_sandboxed, ..load(NEWS, true, false) });
            apart::begins(page, TEST_WEBVIEW_ID, None, Some(first), &process.gate);
            let asked = process.ask(navigate(page, NEWS, NEWS)).unwrap().build();
            let answer = answer_of(&headers);
            assert_eq!(after(&asked, &answer), next, "{is_sandboxed}, {headers:?}");
            [first, friend, page].into_iter().for_each(apart::ends);
        }
    }

    #[test]
    fn an_address_on_the_internet_leads_nobody_home() {
        const HOME: &str = "http://127.0.0.1:3000/";
        const ROUTER: &str = "https://192.168.0.1/";
        /// Who asks for `to` if the person opens `from`, and that leads there.
        fn asker(from: &str, to: &str) -> Asker {
            let process = Process::in_tab(from);
            let page = process.open(from, true, true);
            let asked = process.ask(navigate(page, from, from)).unwrap().build();
            assert!(!is_stranger(&asked));
            assert_eq!(after(&asked, &redirect(from, to)), Next::Move);
            let Move { page, way, .. } = process.moved.try_recv().unwrap();
            let next = Process::in_tab(to);
            next.gate.open(page, Load { way, ..load(to, true, true) });
            let asked = next.ask(navigate(page, to, from)).unwrap().build();
            Asker::read(&headers_with_asker(&asked))
        }
        assert_eq!(asker(NEWS, HOME), Asker::Stranger);
        assert_eq!(asker(NEWS, SHOP), Asker::Person);
        assert_eq!(asker(ROUTER, HOME), Asker::Person);

        // The same without a new process, because the device has a name of the same owner.
        learn("nas.led.example", vec!["192.168.0.7:0".parse().unwrap()]);
        let (from, nas) = ("https://www.led.example/", "https://nas.led.example/");
        let process = Process::in_tab(from);
        let page = process.open(from, true, true);
        let mut asked = process.ask(navigate(page, from, from)).unwrap().build();
        assert_eq!(after(&asked, &redirect(from, nas)), Next::Show);
        // A hacked page doesn't have to say how it got there.
        asked.url_list = vec![UrlWithBlobClaim::new(url(nas), None)];
        assert!(is_stranger(&asked));
    }

    #[test]
    fn pages_that_lead_in_circles_end() {
        let process = Process::in_tab(NEWS);
        let page = process.open(NEWS, true, true);
        let asked = navigate(page, NEWS, NEWS).build();
        for _ in 0..MOST_REDIRECTS {
            assert_eq!(after(&asked, &redirect(NEWS, NEWS)), Next::Show);
        }
        assert_eq!(after(&asked, &redirect(NEWS, NEWS)), Next::GiveUp);
    }

    #[test]
    fn scripts_reach_only_the_cookies_of_the_site_in_the_tab() {
        let ask = |process: &Process, address: &str| {
            let (reply, answer) = new_channel();
            let source = CookieSource::HTTP;
            let question = CoreResourceMsg::GetCookieStringForUrl(url(address), reply, source);
            let went_on = match process.gate.check_network(question) {
                // Cookies that are hidden from scripts stay hidden.
                Some(CoreResourceMsg::GetCookieStringForUrl(_, _, source)) => {
                    matches!(source, CookieSource::NonHTTP)
                }
                _ => {
                    // Whoever is refused gets an answer at once, or the page would wait forever.
                    assert!(answer.recv().unwrap().is_none());
                    false
                }
            };
            let new_cookie = CoreResourceMsg::SetCookiesForUrl(url(address), Vec::new(), source);
            assert_eq!(process.gate.check_network(new_cookie).is_some(), went_on);
            went_on
        };
        assert!(ask(&Process::in_tab(NEWS), NEWS));
        assert!(ask(&Process::in_tab(NEWS), "https://sport.news.example/"));
        assert!(!ask(&Process::in_tab(NEWS), SHOP));
        assert!(!ask(&Process::inside(WIDGET, NEWS), WIDGET));
        // A hacked advertiser on the page of the shop.
        assert!(!ask(&Process::inside(WIDGET, SHOP), SHOP));
    }

    #[test]
    fn a_page_reads_only_its_own_history() {
        allow_names();
        let entry = HistoryStateId::new();
        let news = Process::in_tab(NEWS);
        let shop = Process::in_tab(SHOP);
        let nameless = Process::inside("data:text/html,", NEWS);
        let read = |process: &Process| {
            let (reply, _answer) = new_channel();
            process.gate.check_network(CoreResourceMsg::GetHistoryState(entry, reply)).is_some()
        };
        let write = |process: &Process| {
            let message = CoreResourceMsg::SetHistoryState(entry, Vec::new());
            process.gate.check_network(message).is_some()
        };
        assert!(write(&news) && !write(&shop) && !write(&nameless));
        // The page may come back in another process of the same site.
        assert!(read(&news) && read(&Process::in_tab(NEWS)));
        assert!(!read(&shop) && !read(&nameless));
    }

    #[test]
    fn a_page_gets_only_files_that_the_person_chose() {
        allow_names();
        let other_tab = WebViewId::new(PainterId::next());
        let choose = |tab, address: &str| {
            let id = EmbedderControlId {
                webview_id: tab,
                pipeline_id: PipelineId::new(),
                index: Default::default(),
            };
            let request = FilePickerRequest {
                origin: origin(address),
                current_paths: vec!["/home/me/secrets".into()],
                filter_patterns: Vec::new(),
                allow_select_multiple: false,
                accept_current_paths_for_testing: true,
                select_directory: false,
            };
            let nobody = profile_traits::generic_callback::GenericCallback::new(|_| ()).unwrap();
            let message = FileManagerThreadMsg::SelectFiles(id, request, nobody);
            let message = CoreResourceMsg::ToFileManager(message);
            match Process::in_tab(NEWS).gate.check_network(message)? {
                CoreResourceMsg::ToFileManager(FileManagerThreadMsg::SelectFiles(_, asked, _)) => {
                    Some((asked.accept_current_paths_for_testing, asked.current_paths.len()))
                }
                other => panic!("the gate turned a question into {other:?}"),
            }
        };
        assert_eq!(choose(TEST_WEBVIEW_ID, NEWS), Some((false, 0)));
        assert_eq!(choose(TEST_WEBVIEW_ID, SHOP), None);
        assert_eq!(choose(other_tab, NEWS), None);
    }

    #[test]
    fn a_page_makes_files_only_in_its_own_name() {
        let may_make = |address: &str| {
            let contents =
                BlobBuf { filename: None, type_string: String::new(), size: 0, bytes: Vec::new() };
            let message = FileManagerThreadMsg::PromoteMemory(
                Uuid::new_v4(),
                contents,
                true,
                origin(address),
            );
            Process::in_tab(NEWS)
                .gate
                .check_network(CoreResourceMsg::ToFileManager(message))
                .is_some()
        };
        assert!(may_make(NEWS) && may_make("data:text/html,") && !may_make(SHOP));

        // Whoever is refused gets an answer at once, or the page would wait forever.
        let (reply, answer) = new_channel();
        let message = FileManagerThreadMsg::RevokeBlobURL(Uuid::new_v4(), origin(SHOP), reply);
        let message = CoreResourceMsg::ToFileManager(message);
        assert!(Process::in_tab(NEWS).gate.check_network(message).is_none());
        assert!(answer.recv().unwrap().is_err());
    }

    fn stores(process: &Process, address: &str) -> ImmutableOrigin {
        let (reply, _answer) = new_channel();
        let kind = WebStorageType::Local;
        let message = WebStorageThreadMsg::Length(reply, kind, TEST_WEBVIEW_ID, origin(address));
        match process.gate.check_storage(message) {
            Some(WebStorageThreadMsg::Length(_, _, _, origin)) => origin,
            other => panic!("the gate turned a message into {other:?}"),
        }
    }

    #[test]
    fn a_widget_stores_things_separately_on_every_site() {
        let own = stores(&Process::in_tab(WIDGET), WIDGET);
        assert_eq!(own, origin(WIDGET));
        let inside = |tab| Process::inside(WIDGET, tab);
        let [in_news, in_shop] = [NEWS, SHOP].map(|tab| stores(&inside(tab), WIDGET));
        assert_eq!(in_news, stores(&inside("https://sport.news.example/"), WIDGET));
        assert!(in_news != own && in_shop != own && in_news != in_shop);
        // Different parts of the widget's site stay apart too.
        assert_ne!(in_news, stores(&inside(NEWS), "https://a.widget.example/"));
        assert_ne!(in_news, stores(&inside(NEWS), "https://widget.example:444/"));
        // A site without a name.
        let [first, second] = [(); 2].map(|()| stores(&inside("data:text/html,"), WIDGET));
        assert!(first != second && first != own);
        // A real website can't pretend to be one of these.
        let fake = "https://widget.example._in_.news.example/";
        assert_ne!(in_news, stores(&Process::in_tab(fake), fake));
    }

    #[test]
    fn a_page_is_drawn_only_by_its_own_process() {
        allow_names();
        let (shop, news) = (Process::in_tab(SHOP), Process::in_tab(NEWS));
        let page = PipelineId::new();
        assert!(news.gate.may_draw(page), "the browser hasn't heard of it yet");
        shop.gate.add_page(page);
        assert!(shop.gate.may_draw(page) && !news.gate.may_draw(page));
        // The page moves to another website.
        news.gate.add_page(page);
        assert!(!shop.gate.may_draw(page) && news.gate.may_draw(page));
    }

    #[test]
    fn a_hacked_page_cant_reach_what_other_sites_stored() {
        let real =
            [stores(&Process::in_tab(SHOP), SHOP), stores(&Process::inside(SHOP, NEWS), SHOP)];
        for process in [
            Process::in_tab(NEWS),
            Process::inside(WIDGET, NEWS),
            Process::inside(WIDGET, SHOP),
            Process::inside("data:text/html,", SHOP),
        ] {
            assert!(!real.contains(&stores(&process, SHOP)));
        }
    }

    #[test]
    fn what_a_page_stores_for_one_tab_stays_in_it() {
        allow_names();
        let (gate, own) = (Process::in_tab(NEWS).gate, TEST_WEBVIEW_ID);
        let [opened, other] = [(); 2].map(|()| WebViewId::new(PainterId::next()));
        let may_copy = |src, dest| {
            let (sender, _answer) = new_channel();
            gate.check_storage(WebStorageThreadMsg::Clone { sender, src, dest }).is_some()
        };
        assert!(!may_copy(own, opened), "nobody opened it");
        gate.add_opened_tab(opened, own);
        assert!(!may_copy(own, other) && !may_copy(other, opened) && !may_copy(opened, own));
        gate.add_opened_tab(opened, own);
        assert!(may_copy(own, opened));
        assert!(!may_copy(own, opened), "only a new tab begins with a copy");
        let may_read = |tab| {
            let (reply, _answer) = new_channel();
            let session = WebStorageType::Session;
            gate.check_storage(WebStorageThreadMsg::Keys(reply, session, tab, origin(NEWS)))
                .is_some()
        };
        assert!(may_read(own) && may_read(opened) && !may_read(other));
    }

    #[test]
    fn a_page_cant_give_orders_to_the_whole_browser() {
        let gate = Process::in_tab(NEWS).gate;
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
