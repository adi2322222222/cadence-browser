//! Saves the history and what websites stored, in encrypted files.
//!
//! Websites change something with almost every click, so a thread writes it all down a while later.
//! It sleeps for as long as nothing changes.
//!
//! A website that nobody used keeps nothing. Trackers send people through a page of their own for a
//! moment, on the way from one website to another. There, they can recognise everyone who was there
//! before.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use hedgewren_core::{Url, site};
use hedgewren_engine::{Engine, SiteName, SiteStore};
use hedgewren_vault::{SealedFolder, delete};

use crate::familiar::Familiar;
use crate::history::{History, Visit};
use crate::icon::Icon;
use crate::left::{self, LeftTab, MOST_CLOSED};
use crate::memory::Place;
use crate::mode::Mode;
use crate::recent::Recent;

/// How long something new waits until it is written down. If the browser crashes, that much is lost.
const WAIT: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(20) };
/// How long after its last tab a website that nobody used loses what it stored. Someone may go back.
const STAY: Duration =
    if cfg!(test) { Duration::from_millis(150) } else { Duration::from_secs(10 * 60) };
/// How many websites may keep something. The ones that nobody used for the longest time go first.
const MOST_SITES: usize = 1000;
/// The names of the files in the folder for the history: the pages, the websites that someone opened
/// last, the ones that they use, and the tabs that were open. Whatever deletes the history
/// deletes all of them.
const PAGES: &str = "pages";
const RECENT: &str = "recent";
const FAMILIAR: &str = "familiar";
const TABS: &str = "tabs";

/// Returns what a site stored, like [`hedgewren_engine::gather`].
type Gather = fn(&str) -> Option<Vec<u8>>;

pub struct Keeper {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    place: Option<Place>,
}

struct Shared {
    gather: Gather,
    /// Makes the engine forget what a site stored.
    forget: fn(&str),
    /// Never locked for long, because the network waits for it.
    state: Mutex<State>,
    has_changed: Condvar,
    /// Locked while the files change, so that nothing comes back after someone deleted it.
    files: Mutex<()>,
}

#[derive(Default)]
struct State {
    folders: Option<Arc<Folders>>,
    mode: Mode,
    /// The websites whose files are out of date.
    sites: BTreeSet<String>,
    /// The websites that stored something though nobody used them, and since when no tab shows them.
    strangers: BTreeMap<String, Option<Instant>>,
    /// The websites that someone used since the start. The person may delete them from `familiar`.
    used: BTreeSet<String>,
    /// The websites that are in a tab.
    open: BTreeSet<String>,
    /// The visits that aren't in the file.
    visits: History,
    /// The websites that someone opened last, and whether the file has them.
    recent: Recent,
    has_new_recent: bool,
    /// The websites that someone uses, and whether the file has them.
    familiar: Familiar,
    has_new_familiar: bool,
    /// The tabs that are open now, if the file doesn't have them.
    tabs: Option<Vec<LeftTab>>,
    /// The tabs that someone closed. They are never in a file.
    closed: Vec<LeftTab>,
    /// When to write next.
    due: Option<Instant>,
    ends: bool,
    /// Why the last try didn't work.
    problem: Option<String>,
}

struct Folders {
    place: Place,
    sites: SealedFolder,
    history: SealedFolder,
}

impl Folders {
    fn forget_recent(&self, address: &Url) -> io::Result<()> {
        self.history.change(RECENT, |file| {
            let mut recent = Recent::read(&file?);
            recent.forget(address);
            Some(recent.write())
        })
    }
}

impl State {
    fn has_work(&self) -> bool {
        self.folders.is_some()
            && match self.mode {
                Mode::Everyday => {
                    !self.sites.is_empty()
                        || !self.visits.is_empty()
                        || self.has_new_recent
                        || self.has_new_familiar
                        || self.tabs.is_some()
                }
                Mode::ShortMemory => !self.sites.is_empty(),
                Mode::CleanSlate => false,
            }
    }
}

impl Keeper {
    pub fn new() -> Self {
        Self::with(hedgewren_engine::gather, hedgewren_engine::forget_site)
    }

    fn with(gather: Gather, forget: fn(&str)) -> Self {
        let shared = Arc::new(Shared {
            gather,
            forget,
            state: Mutex::default(),
            has_changed: Condvar::new(),
            files: Mutex::default(),
        });
        let worker = shared.clone();
        Self { shared, thread: Some(thread::spawn(move || worker.work())), place: None }
    }

    /// Sets what to save, and where. Returns whether the place is a new one. Then the engine has to
    /// ask again for everything that it asked for before.
    pub fn set(&mut self, place: Option<Place>, mode: Mode) -> bool {
        // Without a place, nobody chose another one. The last one still has what websites need.
        let new = place.filter(|place| self.place.as_ref() != Some(place));
        let folders = new.as_ref().map(|place| Folders {
            sites: SealedFolder::new(place.sites.clone(), &place.key),
            history: SealedFolder::new(place.history.clone(), &place.key),
            place: place.clone(),
        });
        let read = |name| folders.as_ref().and_then(|folders| folders.history.read(name));
        let (known, familiar) = (read(RECENT), read(FAMILIAR));
        let mut state = lock(&self.shared.state);
        if let Some(folders) = folders {
            state.folders = Some(Arc::new(folders));
            // Someone may have opened a website before they typed the passphrase.
            let mut recent = known.map_or_else(Recent::default, |file| Recent::read(&file));
            recent.merge(std::mem::take(&mut state.recent));
            state.recent = recent;
            let mut all = familiar.map_or_else(Familiar::default, |file| Familiar::read(&file));
            all.merge(std::mem::take(&mut state.familiar));
            state.familiar = all;
        }
        let is_new = new.is_some();
        if is_new || state.mode != mode {
            state.mode = mode;
            self.shared.write_soon(&mut state);
        }
        drop(state);
        self.place = new.or(self.place.take());
        is_new
    }

    /// What the engine asks for the things that websites stored.
    pub fn store(&self) -> Arc<dyn SiteStore> {
        self.shared.clone()
    }

    pub fn visit(&self, visit: Visit) {
        let mut state = lock(&self.shared.state);
        state.recent.add(visit.clone());
        state.has_new_recent = true;
        state.visits.add(visit);
        self.shared.write_soon(&mut state);
    }

    /// The websites that someone opened last.
    pub fn recent(&self) -> Recent {
        lock(&self.shared.state).recent.clone()
    }

    /// Counts a visit to the website of this page, because someone uses it.
    pub fn count_visit(&self, address: &Url) {
        let Some(site) = site(address) else { return };
        let mut state = lock(&self.shared.state);
        state.meet(site);
        if state.familiar.add(site) {
            state.has_new_familiar = true;
        }
        self.shared.write_soon(&mut state);
    }

    /// The same when someone opens this address, if they used the website before. So it doesn't have to
    /// wait for their first click. Without a click ever, nothing counts.
    pub fn come_back(&self, address: &Url) {
        let is_known = |site| lock(&self.shared.state).familiar.knows(site);
        if site(address).is_some_and(is_known) {
            self.count_visit(address);
        }
    }

    /// Lets the website of this page keep what it stores, because an agent works there. It doesn't
    /// count as one that the person uses.
    pub fn count_agent(&self, address: &Url) {
        let Some(site) = site(address) else { return };
        let mut state = lock(&self.shared.state);
        state.meet(site);
        self.shared.write_soon(&mut state);
    }

    /// Notes which websites are in a tab now.
    pub fn look_at(&self, open: impl IntoIterator<Item = SiteName>) {
        let open: BTreeSet<_> = open.into_iter().map(|site| plain(&site.to_string())).collect();
        let mut state = lock(&self.shared.state);
        if state.open == open {
            return;
        }
        for (site, left) in &mut state.strangers {
            if open.contains(site) {
                *left = None;
            } else {
                left.get_or_insert_with(Instant::now);
            }
        }
        state.open = open;
        self.shared.has_changed.notify_one();
    }

    /// The websites that someone came back to.
    pub fn familiar(&self) -> Vec<String> {
        lock(&self.shared.state).familiar.sites()
    }

    /// Remembers the icon of a page, if its website is one of the last.
    pub fn add_icon(&self, address: &Url, icon: &Icon) {
        let mut state = lock(&self.shared.state);
        if state.recent.add_icon(address, icon) {
            state.has_new_recent = true;
            self.shared.write_soon(&mut state);
        }
    }

    /// Takes a website off the last ones. The history keeps its pages.
    pub fn forget_recent(&self, address: &Url) {
        self.shared.delete(|state| {
            state.recent.forget(address);
            let folders = state.folders.clone();
            move || folders.map_or(Ok(()), |folders| folders.forget_recent(address))
        });
    }

    /// The tabs that were open the last time. They are there only until other ones are.
    pub fn last_tabs(&self) -> Vec<LeftTab> {
        let folders = lock(&self.shared.state).folders.clone();
        let file = folders.and_then(|folders| folders.history.read(TABS));
        file.map_or_else(Vec::new, |file| left::read(&file))
    }

    /// Remembers the open tabs for the next time.
    pub fn keep_tabs(&self, tabs: Vec<LeftTab>) {
        let mut state = lock(&self.shared.state);
        state.tabs = Some(tabs);
        self.shared.write_soon(&mut state);
    }

    /// Remembers a tab that someone closed, until the browser closes.
    pub fn add_closed(&self, tab: LeftTab) {
        let closed = &mut lock(&self.shared.state).closed;
        if closed.len() == MOST_CLOSED {
            closed.remove(0);
        }
        closed.push(tab);
    }

    /// The tab that someone closed last, which then isn't a closed one any more.
    pub fn take_closed(&self) -> Option<LeftTab> {
        lock(&self.shared.state).closed.pop()
    }

    pub fn has_closed(&self) -> bool {
        !lock(&self.shared.state).closed.is_empty()
    }

    /// Everything that the browser remembers now, whether or not it stays.
    pub fn history(&self) -> History {
        let (folders, visits) = {
            let state = lock(&self.shared.state);
            (state.folders.clone(), state.visits.clone())
        };
        let file = folders.and_then(|folders| folders.history.read(PAGES));
        let mut history = file.map_or_else(History::default, |file| History::read(&file));
        history.merge(visits);
        history
    }

    pub fn forget_visit(&self, address: &Url) {
        self.shared.delete(|state| {
            state.visits.forget(address);
            state.recent.forget(address);
            // Its name would still say that someone was there.
            let site = site(address).unwrap_or_default();
            state.familiar.forget(site);
            state.closed.retain(|tab| tab.address != *address);
            let folders = state.folders.clone();
            move || {
                let Some(folders) = folders else { return Ok(()) };
                folders.forget_recent(address)?;
                folders.history.change(FAMILIAR, |file| {
                    let mut familiar = Familiar::read(&file?);
                    familiar.forget(site);
                    Some(familiar.write())
                })?;
                folders.history.change(PAGES, |file| {
                    let mut history = History::read(&file?);
                    history.forget(address);
                    Some(history.write())
                })
            }
        });
    }

    pub fn forget_history(&self) {
        self.shared.delete(|state| {
            state.visits = History::default();
            state.recent = Recent::default();
            state.has_new_recent = false;
            state.familiar = Familiar::default();
            state.has_new_familiar = false;
            state.tabs = None;
            state.closed.clear();
            let folders = state.folders.clone();
            move || folders.map_or(Ok(()), |folders| delete(&folders.place.history))
        });
    }

    /// Deletes what websites stored, here and in the engine.
    pub fn forget_sites(&self, engine: &Engine) {
        self.shared.delete(|state| {
            state.sites.clear();
            state.strangers.clear();
            let folders = state.folders.clone();
            move || {
                let result = folders.map_or(Ok(()), |folders| delete(&folders.place.sites));
                // The files went first, so the engine can't bring any of it back.
                engine.forget_sites();
                result
            }
        });
    }

    /// Why something couldn't be saved or deleted.
    pub fn problem(&self) -> Option<String> {
        lock(&self.shared.state).problem.clone()
    }

    /// Writes down what is left. The engine still has to be there.
    pub fn finish(&mut self) {
        lock(&self.shared.state).ends = true;
        self.shared.has_changed.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
            self.shared.save();
        }
    }
}

impl Shared {
    fn work(&self) {
        let mut state = lock(&self.state);
        while !state.ends {
            let now = Instant::now();
            let next = state.due.into_iter().chain(state.next_farewell()).min();
            state = match next.map(|next| next.saturating_duration_since(now)) {
                None => self.has_changed.wait(state).unwrap_or_else(PoisonError::into_inner),
                Some(Duration::ZERO) => {
                    let is_due = state.due.take_if(|due| *due <= now).is_some();
                    drop(state);
                    if is_due {
                        self.save();
                    }
                    self.forget_strangers(now);
                    lock(&self.state)
                }
                Some(left) => {
                    let result = self.has_changed.wait_timeout(state, left);
                    result.unwrap_or_else(PoisonError::into_inner).0
                }
            };
        }
    }

    fn write_soon(&self, state: &mut State) {
        if state.due.is_none() && state.has_work() {
            state.due = Some(Instant::now() + WAIT);
            self.has_changed.notify_one();
        }
    }

    /// Writes everything that is new and that should stay.
    fn save(&self) {
        let _turn = lock(&self.files);
        let (folders, sites, strangers, visits, recent, familiar, tabs) = {
            let mut state = lock(&self.state);
            if !state.has_work() {
                return;
            }
            let Some(folders) = state.folders.clone() else { return };
            let keeps_history = state.mode == Mode::Everyday;
            let visits =
                if keeps_history { std::mem::take(&mut state.visits) } else { History::default() };
            let is_new = keeps_history && std::mem::take(&mut state.has_new_recent);
            let recent = is_new.then(|| state.recent.clone());
            let is_new = keeps_history && std::mem::take(&mut state.has_new_familiar);
            let familiar = is_new.then(|| state.familiar.clone());
            let tabs = if keeps_history { state.tabs.take() } else { None };
            let strangers: BTreeSet<_> = state.strangers.keys().cloned().collect();
            let sites = std::mem::take(&mut state.sites);
            (folders, sites, strangers, visits, recent, familiar, tabs)
        };

        let mut problem = None;
        let (mut left, mut known) = (BTreeSet::new(), Vec::new());
        let has_sites = !sites.is_empty();
        for site in sites {
            // Without an answer, the network isn't ready yet.
            let result = (self.gather)(&site).map(|kept| {
                folders.sites.change(&site, |before| {
                    // It has a file, so someone used it before.
                    if before.is_none() && strangers.contains(&site) {
                        left.insert(site.clone());
                        return None;
                    }
                    known.push(site.clone());
                    Some(kept).filter(|kept| !kept.is_empty())
                })
            });
            if !matches!(result, Some(Ok(()))) {
                left.insert(site);
            }
            problem = problem.or(result.and_then(Result::err));
        }
        if has_sites && let Err(error) = folders.sites.keep_newest(MOST_SITES) {
            problem = problem.or(Some(error));
        }
        let mut unsaved = None;
        if !visits.is_empty() {
            let result = folders.history.change(PAGES, |file| {
                // Another window may have written there too.
                let mut history = file.map_or_else(History::default, |file| History::read(&file));
                history.merge(visits.clone());
                Some(history.write())
            });
            if let Err(error) = result {
                problem = problem.or(Some(error));
                unsaved = Some(visits);
            }
        }

        let mut has_new_recent = false;
        if let Some(recent) = recent {
            let result = folders.history.change(RECENT, |file| {
                let mut all = file.map_or_else(Recent::default, |file| Recent::read(&file));
                all.merge(recent);
                Some(all.write())
            });
            has_new_recent = result.is_err();
            problem = problem.or(result.err());
        }
        let mut has_new_familiar = false;
        if let Some(familiar) = familiar {
            let result = folders.history.change(FAMILIAR, |file| {
                let mut all = file.map_or_else(Familiar::default, |file| Familiar::read(&file));
                all.merge(familiar);
                Some(all.write())
            });
            has_new_familiar = result.is_err();
            problem = problem.or(result.err());
        }
        if let Some(tabs) = tabs {
            // Of two windows, the one that changed last counts.
            let write =
                |_| Some(tabs).filter(|tabs| !tabs.is_empty()).map(|tabs| left::write(&tabs));
            problem = problem.or(folders.history.change(TABS, write).err());
        }

        let mut state = lock(&self.state);
        state.has_new_recent |= has_new_recent;
        state.has_new_familiar |= has_new_familiar;
        // They get another try once something else changes.
        state.sites.extend(left);
        state.strangers.retain(|site, _| !known.contains(site));
        if let Some(visits) = unsaved {
            state.visits.merge(visits);
        }
        state.set_problem(problem);
    }

    /// Makes the engine forget the websites that nobody used and that no tab shows any more.
    fn forget_strangers(&self, now: Instant) {
        let _turn = lock(&self.files);
        let (folders, gone) = {
            let mut state = lock(&self.state);
            let is_gone = |left: &Option<Instant>| left.is_some_and(|left| now >= left + STAY);
            let gone: Vec<_> = state.strangers.extract_if(.., |_, left| is_gone(left)).collect();
            (state.folders.clone(), gone)
        };
        for (site, _) in gone {
            // This one only had nothing new to write down.
            if folders.as_ref().is_some_and(|folders| folders.sites.read(&site).is_some()) {
                continue;
            }
            lock(&self.state).sites.remove(&site);
            (self.forget)(&site);
        }
    }

    /// Deletes something. `prepare` takes it out of what waits, and returns what to do with files.
    fn delete<F: FnOnce() -> io::Result<()>>(&self, prepare: impl FnOnce(&mut State) -> F) {
        let _turn = lock(&self.files);
        let change_files = prepare(&mut lock(&self.state));
        let problem = change_files().err();
        lock(&self.state).set_problem(problem);
    }
}

impl State {
    /// Notes that someone uses a website.
    fn meet(&mut self, site: &str) {
        let site = plain(site);
        self.strangers.remove(&site);
        self.used.insert(site);
    }

    /// When the next website has to go that nobody used.
    fn next_farewell(&self) -> Option<Instant> {
        self.strangers.values().flatten().min().map(|left| *left + STAY)
    }

    fn set_problem(&mut self, problem: Option<io::Error>) {
        if let Some(error) = &problem {
            eprintln!("hedgewren: can't change the history or the data of websites: {error}");
        }
        self.problem = problem.map(|error| error.to_string());
    }
}

impl SiteStore for Shared {
    fn load(&self, site: &str) -> Option<Vec<u8>> {
        let folders = lock(&self.state).folders.clone()?;
        folders.sites.read(site)
    }

    fn changed(&self, site: &str) {
        let mut state = lock(&self.state);
        if !state.sites.contains(site) {
            state.sites.insert(site.to_owned());
        }
        let is_known = state.used.contains(site) || state.familiar.knows(site);
        if !is_known && !state.strangers.contains_key(site) {
            let left = (!state.open.contains(site)).then(Instant::now);
            state.strangers.insert(site.to_owned(), left);
            self.has_changed.notify_one();
        }
        self.write_soon(&mut state);
    }
}

/// The name of a site the way that the engine writes it, which is without the brackets of an address.
fn plain(site: &str) -> String {
    site.trim_matches(['[', ']']).to_owned()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use hedgewren_engine::site_name;
    use hedgewren_vault::FolderKey;
    use tempfile::TempDir;

    use super::*;

    fn stored(site: &str) -> Option<Vec<u8>> {
        match site {
            "empty.example" => Some(Vec::new()),
            "slow.example" => None,
            site => Some(format!("what {site} stored").into_bytes()),
        }
    }

    /// What the engine had to forget, in all tests.
    static FORGOTTEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn forget(site: &str) {
        lock(&FORGOTTEN).push(site.to_owned());
    }

    fn is_forgotten(site: &str) -> bool {
        lock(&FORGOTTEN).iter().any(|other| other == site)
    }

    fn visit(name: &str) -> Visit {
        Visit::new(Url::parse(&format!("https://{name}.example/")).unwrap(), name).unwrap()
    }

    fn titles(keeper: &Keeper) -> Vec<String> {
        keeper.history().visits().iter().map(|visit| visit.title.clone()).collect()
    }

    /// The websites that the sidebar shows.
    fn recent(keeper: &Keeper) -> Vec<String> {
        keeper.recent().sites().iter().map(|site| site.title.clone()).collect()
    }

    /// Whether the browser knows that someone used a website.
    fn knows_visits(keeper: &Keeper) -> bool {
        lock(&keeper.shared.state).familiar != Familiar::default()
    }

    fn knows_name(keeper: &Keeper, site: &str) -> bool {
        lock(&keeper.shared.state).familiar.knows(site)
    }

    fn place() -> (TempDir, Place) {
        let folder = tempfile::tempdir().unwrap();
        let [sites, history] = ["sites", "history"].map(|name| folder.path().join(name));
        (folder, Place { sites, history, key: FolderKey::random() })
    }

    fn keeper(place: &Place, mode: Mode) -> Keeper {
        let mut keeper = Keeper::with(stored, forget);
        assert!(keeper.set(Some(place.clone()), mode));
        assert!(!keeper.set(Some(place.clone()), mode));
        keeper
    }

    /// Waits until the keeper itself wrote a file of the history. That can take a second or more,
    /// because a virus scanner may hold on to a file.
    fn wait_for(name: &str, keeper: &Keeper, place: &Place) {
        let history = SealedFolder::new(place.history.clone(), &place.key);
        let end = Instant::now() + Duration::from_secs(30);
        while history.read(name).is_none() {
            assert!(Instant::now() < end, "nobody wrote {name}");
            thread::sleep(WAIT / 5);
        }
        // It holds on to this until everything else is written too.
        drop(lock(&keeper.shared.files));
    }

    #[test]
    fn each_mode_saves_what_it_says() {
        for (mode, keeps_sites, keeps_history) in [
            (Mode::Everyday, true, true),
            (Mode::ShortMemory, true, false),
            (Mode::CleanSlate, false, false),
        ] {
            let (_folder, place) = place();
            let mut keeper = keeper(&place, mode);
            keeper.store().changed("one.example");
            keeper.visit(visit("one"));
            keeper.count_visit(&visit("one").address);
            // Until the browser closes, the person can see the page in every mode.
            assert_eq!(titles(&keeper), ["one"]);
            keeper.finish();
            assert_eq!(place.sites.exists(), keeps_sites, "{mode:?}");
            assert_eq!(place.history.exists(), keeps_history, "{mode:?}");

            let next = self::keeper(&place, mode);
            assert_eq!(next.store().load("one.example").is_some(), keeps_sites);
            assert_eq!(titles(&next).len(), usize::from(keeps_history));
            assert_eq!(recent(&next).len(), usize::from(keeps_history));
            assert_eq!(knows_visits(&next), keeps_history);
        }
    }

    #[test]
    fn a_crash_loses_only_the_last_moments() {
        let (_folder, place) = place();
        let keeper = keeper(&place, Mode::Everyday);
        for name in ["one", "empty", "slow"] {
            keeper.store().changed(&format!("{name}.example"));
            keeper.count_agent(&visit(name).address);
        }
        keeper.visit(visit("one"));
        wait_for(RECENT, &keeper, &place);
        // This one never finishes.
        let next = self::keeper(&place, Mode::Everyday);
        assert_eq!(next.store().load("one.example"), stored("one.example"));
        assert_eq!(next.store().load("empty.example"), None);
        assert_eq!(titles(&next), ["one"]);
        assert!(keeper.problem().is_none());
        // What wasn't ready gets another try, and nothing is written while nothing changes.
        let state = lock(&keeper.shared.state);
        assert_eq!(state.sites.iter().collect::<Vec<_>>(), ["slow.example"]);
        assert!(state.due.is_none() && state.visits.is_empty());
    }

    #[test]
    fn who_only_sends_someone_on_keeps_nothing() {
        let (_folder, place) = place();
        let mut keeper = keeper(&place, Mode::Everyday);
        let site = |name: &str| site_name(&visit(name).address).unwrap();
        // Someone clicks in the first one, reads the second one, and the third one only sends them on.
        keeper.look_at([site("used"), site("read")]);
        for name in ["used", "read", "bounce"] {
            keeper.store().changed(&format!("{name}.example"));
        }
        keeper.count_visit(&visit("used").address);
        let end = Instant::now() + Duration::from_secs(30);
        while !is_forgotten("bounce.example") {
            assert!(Instant::now() < end, "it still knows who was there");
            thread::sleep(STAY / 5);
        }
        assert!(!is_forgotten("read.example"), "its tab is still open");
        keeper.look_at([]);
        while !is_forgotten("read.example") {
            assert!(Instant::now() < end, "it still knows who was there");
            thread::sleep(STAY / 5);
        }
        assert!(!is_forgotten("used.example"));
        // Nobody clicks this time, but the website already has a file.
        keeper.finish();
        let next = self::keeper(&place, Mode::ShortMemory);
        lock(&next.shared.state).familiar = Familiar::default();
        next.store().changed("used.example");
        next.store().changed("new.example");
        while !is_forgotten("new.example") {
            assert!(Instant::now() < end, "it still knows who was there");
            thread::sleep(STAY / 5);
        }
        assert!(!is_forgotten("used.example"));
        let loads = |name| next.store().load(name).is_some();
        assert!(loads("used.example") && !loads("read.example") && !loads("bounce.example"));
        assert!(!loads("new.example"));
    }

    #[test]
    fn someone_comes_back_only_to_what_they_used() {
        let (_folder, place) = place();
        let keeper = keeper(&place, Mode::Everyday);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let an_hour_ago = now.as_secs() / 60 - 60;
        let known = format!(r#"{{"known.example":[{an_hour_ago}]}}"#);
        lock(&keeper.shared.state).familiar = Familiar::read(known.as_bytes());
        for _ in 0..2 {
            keeper.come_back(&visit("new").address);
        }
        assert!(keeper.familiar().is_empty() && !knows_name(&keeper, "new.example"));
        keeper.come_back(&visit("known").address);
        assert_eq!(keeper.familiar(), ["known.example"]);
    }

    #[test]
    fn what_someone_deletes_is_gone() {
        let (_folder, place) = place();
        let mut keeper = keeper(&place, Mode::Everyday);
        for name in ["one", "two", "three"] {
            keeper.visit(visit(name));
        }
        keeper.count_visit(&visit("two").address);
        wait_for(FAMILIAR, &keeper, &place);
        assert!(knows_visits(&self::keeper(&place, Mode::Everyday)));
        keeper.visit(visit("four"));
        keeper.forget_visit(&visit("two").address);
        keeper.forget_visit(&visit("four").address);
        assert_eq!(titles(&keeper), ["one", "three"]);
        assert_eq!(recent(&keeper), ["three", "one"]);
        keeper.forget_recent(&visit("one").address);
        keeper.finish();
        let mut keeper = self::keeper(&place, Mode::Everyday);
        assert_eq!(titles(&keeper), ["one", "three"]);
        assert_eq!(recent(&keeper), ["three"]);
        assert!(!knows_visits(&keeper));

        keeper.visit(visit("five"));
        keeper.count_visit(&visit("five").address);
        keeper.forget_history();
        assert!(titles(&keeper).is_empty() && recent(&keeper).is_empty());
        assert!(!knows_visits(&keeper));
        keeper.finish();
        assert!(!place.history.exists());
    }

    #[test]
    fn tabs_are_as_secret_as_the_history() {
        let tab = |name: &str| LeftTab {
            address: visit(name).address,
            title: name.to_owned(),
            icon: Some(Icon::filled(1)),
            space: 2,
            opened_by: None,
            is_front: name == "two",
        };
        let (_folder, place) = place();
        let mut keeper = keeper(&place, Mode::Everyday);
        keeper.keep_tabs(vec![tab("one"), tab("two")]);
        keeper.add_closed(tab("three"));
        keeper.finish();

        let mut keeper = self::keeper(&place, Mode::Everyday);
        assert_eq!(keeper.last_tabs(), [tab("one"), tab("two")]);
        assert!(!keeper.has_closed(), "closed tabs come back only until the browser closes");
        for number in 0..=MOST_CLOSED {
            keeper.add_closed(tab(&number.to_string()));
        }
        let closed = std::iter::from_fn(|| keeper.take_closed()).map(|tab| tab.title);
        assert!(closed.eq((1..=MOST_CLOSED).rev().map(|number| number.to_string())));

        keeper.add_closed(tab("four"));
        keeper.forget_history();
        assert!(keeper.last_tabs().is_empty() && !keeper.has_closed());
        keeper.finish();
        assert!(!place.history.exists());
    }

    #[test]
    fn an_icon_is_there_the_next_time() {
        let (_folder, place) = place();
        let mut keeper = keeper(&place, Mode::Everyday);
        keeper.visit(visit("one"));
        wait_for(RECENT, &keeper, &place);
        // It comes after the page, and is all that is new.
        keeper.add_icon(&visit("one").address, &Icon::filled(1));
        keeper.finish();
        let next = self::keeper(&place, Mode::Everyday);
        assert_eq!(next.recent().sites()[0].icon, Some(Icon::filled(1)));
    }

    #[test]
    fn someone_can_change_their_mind() {
        let (_folder, place) = place();
        let mut keeper = keeper(&place, Mode::CleanSlate);
        keeper.store().changed("one.example");
        keeper.count_visit(&visit("one").address);
        keeper.visit(visit("one"));
        thread::sleep(WAIT * 10);
        assert!(!place.sites.exists() && !place.history.exists());
        // The browser has no place for a mode that keeps nothing, but this one stays.
        assert!(!keeper.set(None, Mode::CleanSlate));
        assert!(!keeper.set(Some(place.clone()), Mode::Everyday));
        wait_for(RECENT, &keeper, &place);
        assert!(place.sites.exists() && place.history.exists());
        // Someone who begins with a new file has a new key.
        let other = Place { key: FolderKey::random(), ..place.clone() };
        assert!(keeper.set(Some(other), Mode::Everyday));
        assert_eq!(keeper.store().load("one.example"), None);
        keeper.finish();
    }
}
